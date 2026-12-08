//! Prioritas dokumen: apakah sebuah PO bertanda **mendesak**.
//!
//! Latar belakangnya sederhana dan operasional: sebagian Purchase Order datang dengan
//! tanda "SEGERA" di kop dokumen. Tanpa dukungan sistem, tanda itu hanya teks yang harus
//! dibaca ulang manusia, sementara antrean tinjauan tetap urut tanggal — dokumen mendesak
//! bisa tertinggal justru karena baru masuk.
//!
//! Aturan modul ini:
//!
//! 1. **Deteksi = pencocokan kata utuh, bukan `contains`.** `"priority"` di template
//!    prompt atau `"normal"` di kalimat catatan tidak boleh dianggap tanda mendesak.
//! 2. **Label boleh dan tidak boleh dipercaya pada saat yang sama.** Nilai JSON dari LLM
//!    (`priority: "urgent"`) dipakai bila ada, tetapi label yang *terbaca di dokumen*
//!    selalu dibandingkan dengannya; bila keduanya berbeda, itu **konflik** yang harus
//!    ditinjau manusia, bukan diselesaikan diam-diam.
//! 3. **Tidak ada tebakan dari angka.** Nilai besar atau tanggal dekat tidak membuat PO
//!    menjadi mendesak. Hanya penanda tertulis yang dihitung — kalau tidak, "urgent"
//!    kehilangan arti dan presisi deteksinya tidak bisa diukur (lihat E7 di `docs/10`).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Prioritas dokumen. Dua nilai saja, sesuai `CHECK` di skema database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    /// Dokumen biasa.
    #[default]
    Normal,
    /// Dokumen bertanda SEGERA/mendesak — didahulukan di antrean tinjauan.
    Urgent,
}

impl Priority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Priority::Normal => "normal",
            Priority::Urgent => "urgent",
        }
    }

    pub fn label_id(&self) -> &'static str {
        match self {
            Priority::Normal => "normal",
            Priority::Urgent => "mendesak",
        }
    }

    pub fn is_urgent(&self) -> bool {
        *self == Priority::Urgent
    }

    /// Baca nilai dari database/JSON. Nilai tak dikenal **gagal keras** di sini; pemanggil
    /// yang berhadapan dengan data lama memakai [`Priority::from_db_lenient`].
    pub fn parse(s: &str) -> Option<Priority> {
        match s.trim().to_lowercase().as_str() {
            "normal" | "biasa" | "rutin" => Some(Priority::Normal),
            "urgent" | "mendesak" | "segera" | "prioritas" | "tinggi" => Some(Priority::Urgent),
            _ => None,
        }
    }

    /// Seperti [`Priority::parse`], tetapi nilai kosong/tak dikenal menjadi `Normal`.
    ///
    /// Dipakai saat membaca baris lama (sebelum migrasi 0003) yang tidak punya kolom
    /// prioritas: menganggapnya mendesak akan menaikkan urutan tanpa dasar.
    pub fn from_db_lenient(s: Option<&str>) -> Priority {
        s.and_then(Priority::parse).unwrap_or(Priority::Normal)
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Dari mana nilai prioritas berasal. Disimpan agar presisi deteksi bisa dihitung tanpa
/// mencampur penetapan manusia dengan hasil bacaan mesin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrioritySource {
    /// Label prioritas terbaca dari dokumen (banner "SEGERA" atau baris "Prioritas").
    Dokumen,
    /// Ditetapkan operator lewat halaman tinjauan.
    Manual,
    /// Berasal dari dataset/seed, bukan dari pembacaan dokumen.
    Dataset,
    /// Tidak diketahui — baris lama atau data yang dibuat sebelum kolom ini ada.
    #[default]
    TidakDiketahui,
}

impl PrioritySource {
    pub fn as_str(&self) -> &'static str {
        match self {
            PrioritySource::Dokumen => "dokumen",
            PrioritySource::Manual => "manual",
            PrioritySource::Dataset => "dataset",
            PrioritySource::TidakDiketahui => "tidak_diketahui",
        }
    }

    /// Nilai yang disimpan ke database; `None` berarti NULL (tidak diketahui).
    pub fn to_db(self) -> Option<&'static str> {
        match self {
            PrioritySource::Dokumen => Some("dokumen"),
            PrioritySource::Manual => Some("manual"),
            PrioritySource::Dataset => Some("dataset"),
            PrioritySource::TidakDiketahui => None,
        }
    }

    pub fn from_db(s: Option<&str>) -> PrioritySource {
        match s.map(str::trim) {
            Some("dokumen") => PrioritySource::Dokumen,
            Some("manual") => PrioritySource::Manual,
            Some("dataset") => PrioritySource::Dataset,
            _ => PrioritySource::TidakDiketahui,
        }
    }
}

/// Hasil menafsirkan label prioritas dari teks dokumen (OCR atau teks mentah LLM).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriorityReading {
    /// Nilai yang disimpulkan dari teks.
    pub priority: Priority,
    /// Apakah teks benar-benar menyebut prioritas (banner atau baris label). `false`
    /// berarti "tidak ada penanda", yang **bukan** bukti dokumen normal.
    pub mentioned: bool,
    /// Potongan teks yang menjadi dasar — disimpan untuk ditampilkan di halaman tinjauan.
    pub evidence: Option<String>,
}

impl PriorityReading {
    fn none() -> Self {
        PriorityReading {
            priority: Priority::Normal,
            mentioned: false,
            evidence: None,
        }
    }
}

/// Frasa penanda mendesak. Dicocokkan sebagai **kata utuh** setelah normalisasi.
const URGENT_PHRASES: [&str; 5] = ["segera", "urgent", "mendesak", "prioritas tinggi", "rush"];

/// Frasa penanda normal yang eksplisit.
const NORMAL_PHRASES: [&str; 3] = ["normal", "biasa", "rutin"];

/// Label baris yang memuat prioritas: `Prioritas : SEGERA (mendesak)`.
const PRIORITY_LABELS: [&str; 4] = ["prioritas", "priority", "sifat", "tingkat urgensi"];

/// Normalisasi untuk pencocokan: huruf kecil, tanda baca → spasi, spasi tunggal.
fn fold(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    // `haystack` sudah ternormalisasi menjadi kata dipisah spasi tunggal; menambahkan
    // spasi di kedua ujung membuat pencocokan tidak bisa menempel di tengah kata lain
    // (`segerakan`, `urgently`).
    format!(" {haystack} ").contains(&format!(" {phrase} "))
}

/// Cari nilai prioritas dari teks dokumen.
///
/// Urutan yang dipakai — dan alasannya:
/// 1. **Banner** (`*** SEGERA - PRIORITAS TINGGI ***`) lebih dulu: itu sinyal yang paling
///    menonjol di halaman dan yang dilihat manusia saat memilah berkas.
/// 2. **Baris label** (`Prioritas : ...`) berikutnya; nilainya bisa menyebut "normal",
///    sehingga dokumen normal pun punya bukti tertulis.
/// 3. Bila keduanya tidak ada, hasilnya "tidak disebut" — bukan "normal".
pub fn read_priority(text: &str) -> PriorityReading {
    let folded = fold(text);

    for phrase in URGENT_PHRASES {
        if contains_phrase(&folded, phrase) {
            return PriorityReading {
                priority: Priority::Urgent,
                mentioned: true,
                evidence: Some(phrase.to_string()),
            };
        }
    }

    // Baris label: nilai sesudah ':' menentukan prioritas. Label tanpa titik dua
    // (`Prioritas SEGERA`) juga diterima karena OCR sering menghilangkannya.
    for line in text.lines() {
        let lower = fold(line);
        let has_label = PRIORITY_LABELS.iter().any(|l| contains_phrase(&lower, l));
        if !has_label {
            continue;
        }
        let value = match line.split_once(':') {
            Some((_, v)) => v,
            None => line,
        };
        let value_folded = fold(value);
        if URGENT_PHRASES
            .iter()
            .any(|p| contains_phrase(&value_folded, p))
        {
            return PriorityReading {
                priority: Priority::Urgent,
                mentioned: true,
                evidence: Some(line.trim().to_string()),
            };
        }
        if let Some(p) = NORMAL_PHRASES
            .iter()
            .find(|p| contains_phrase(&value_folded, p))
        {
            return PriorityReading {
                priority: Priority::Normal,
                mentioned: true,
                evidence: Some(format!("{} ({p})", line.trim())),
            };
        }
    }

    PriorityReading::none()
}

/// Sumber penetapan prioritas untuk satu dokumen, setelah label LLM dan label dokumen
/// dibandingkan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PriorityDecision {
    /// Kedua sisi menyebut prioritas dan nilainya sama.
    Sepakat(Priority),
    /// **Tidak ada** label prioritas di kedua sisi.
    ///
    /// Dibedakan dari `Sepakat(Normal)` dengan sengaja: hasilnya memang "normal", tetapi
    /// tidak ada bukti tertulis apa pun. Kalau keduanya dianggap sama, dokumen tanpa label
    /// akan tercatat "prioritas terbaca dari dokumen" — dan presisi deteksi di BAB 5
    /// menggelembung karena pembilangnya berisi dokumen yang bukan hasil deteksi.
    TanpaPenanda,
    /// Hanya LLM yang menyebut (label dokumen tidak terbaca).
    DariLlm(Priority),
    /// Hanya dokumen yang menyebut.
    DariDokumen(Priority),
    /// Keduanya menyebut, tetapi berbeda nilai — wajib ditinjau manusia.
    Konflik {
        llm: Priority,
        dokumen: Priority,
        evidence: Option<String>,
    },
}

impl PriorityDecision {
    /// Prioritas yang dipakai sistem. Pada konflik, yang dipilih adalah **yang lebih
    /// mendesak**: menaikkan urutan tinjauan selalu aman (dokumen hanya diperiksa lebih
    /// awal), sedangkan menurunkannya bisa membuat PO mendesak menunggu di belakang.
    pub fn priority(&self) -> Priority {
        match self {
            PriorityDecision::Sepakat(p) | PriorityDecision::DariLlm(p) => *p,
            PriorityDecision::DariDokumen(p) => *p,
            PriorityDecision::TanpaPenanda => Priority::Normal,
            PriorityDecision::Konflik { llm, dokumen, .. } => {
                if llm.is_urgent() || dokumen.is_urgent() {
                    Priority::Urgent
                } else {
                    Priority::Normal
                }
            }
        }
    }

    pub fn source(&self) -> PrioritySource {
        match self {
            PriorityDecision::Sepakat(_) | PriorityDecision::DariDokumen(_) => {
                PrioritySource::Dokumen
            }
            PriorityDecision::TanpaPenanda => PrioritySource::TidakDiketahui,
            PriorityDecision::DariLlm(_) => PrioritySource::Manual,
            // Konflik belum diputuskan mesin; sumbernya dibiarkan tidak diketahui sampai
            // operator memilih. Mencatatnya sebagai `dokumen` akan menggelembungkan
            // hitungan presisi deteksi di BAB 5.
            PriorityDecision::Konflik { .. } => PrioritySource::TidakDiketahui,
        }
    }

    pub fn is_conflict(&self) -> bool {
        matches!(self, PriorityDecision::Konflik { .. })
    }

    /// Catatan untuk ditampilkan di halaman tinjauan (bukan untuk disimpan sebagai error).
    pub fn note(&self) -> Option<String> {
        match self {
            PriorityDecision::TanpaPenanda => None,
            PriorityDecision::Konflik {
                llm,
                dokumen,
                evidence,
            } => Some(format!(
                "Prioritas berbeda: mesin menyebut '{llm}', dokumen menyebut '{dokumen}'{}. \
                 Ditampilkan sebagai mendesak sampai diputuskan operator.",
                evidence
                    .as_deref()
                    .map(|e| format!(" ({e})"))
                    .unwrap_or_default()
            )),
            _ => None,
        }
    }
}

/// Gabungkan label dari LLM (`priority` di JSON) dengan bacaan teks dokumen.
pub fn decide(llm: Option<Priority>, text: &str) -> PriorityDecision {
    let reading = read_priority(text);
    match (llm, reading.mentioned) {
        (Some(l), false) => PriorityDecision::DariLlm(l),
        (Some(l), true) if l == reading.priority => PriorityDecision::Sepakat(l),
        (None, true) => PriorityDecision::DariDokumen(reading.priority),
        (None, false) => PriorityDecision::TanpaPenanda,
        (Some(l), true) => PriorityDecision::Konflik {
            llm: l,
            dokumen: reading.priority,
            evidence: reading.evidence,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOKUMEN_URGENT: &str = "\
*** SEGERA - PRIORITAS TINGGI ***
PURCHASE ORDER
No. PO : PO/2026/00007
Kepada : PT Sinar Abadi Teknik
Prioritas : SEGERA (mendesak)
TOTAL Rp 2.519.700";

    const DOKUMEN_NORMAL: &str = "\
PURCHASE ORDER
No. PO : PO/2026/00008
Kepada : PT Sinar Abadi Teknik
Prioritas : Normal
TOTAL Rp 2.519.700";

    #[test]
    fn banner_mendesak_terbaca() {
        let r = read_priority(DOKUMEN_URGENT);
        assert_eq!(r.priority, Priority::Urgent);
        assert!(r.mentioned);
    }

    #[test]
    fn label_normal_eksplisit_dihormati() {
        let r = read_priority(DOKUMEN_NORMAL);
        assert_eq!(r.priority, Priority::Normal);
        assert!(
            r.mentioned,
            "baris 'Prioritas : Normal' adalah bukti tertulis, bukan ketiadaan penanda"
        );
    }

    #[test]
    fn dokumen_tanpa_penanda_tidak_dianggap_menyebut() {
        let r = read_priority("PURCHASE ORDER\nNo. PO : PO/2026/1\nTOTAL Rp 1.000");
        assert_eq!(r.priority, Priority::Normal);
        assert!(!r.mentioned);
        assert_eq!(r.evidence, None);
    }

    #[test]
    fn kata_di_dalam_kata_lain_tidak_dihitung() {
        // "prioritas" muncul sebagai bagian kalimat catatan, bukan sebagai label/penanda;
        // dan "urgently"/"segerakan" bukan tanda. Ini yang membedakan pencocokan kata utuh
        // dari `contains` naif.
        let teks = "Catatan: kirim segerakan bila memungkinkan, urgently needed";
        let r = read_priority(teks);
        assert!(
            !r.mentioned,
            "frasa yang menempel pada kata lain tidak boleh dianggap penanda: {r:?}"
        );
    }

    #[test]
    fn baris_label_tanpa_titik_dua_tetap_terbaca() {
        // OCR sering menghilangkan titik dua; label dan nilainya masih berurutan.
        let r = read_priority("Prioritas SEGERA\nNo. PO : PO/2026/2");
        assert_eq!(r.priority, Priority::Urgent);
    }

    #[test]
    fn konflik_llm_vs_dokumen_memilih_yang_mendesak() {
        let d = decide(Some(Priority::Normal), DOKUMEN_URGENT);
        assert!(d.is_conflict());
        assert_eq!(d.priority(), Priority::Urgent);
        assert_eq!(d.source(), PrioritySource::TidakDiketahui);
        assert!(d.note().unwrap().contains("berbeda"));
    }

    #[test]
    fn llm_saja_tanpa_penanda_dokumen() {
        let d = decide(Some(Priority::Urgent), "No. PO : PO/2026/3");
        assert_eq!(d, PriorityDecision::DariLlm(Priority::Urgent));
        assert_eq!(d.source(), PrioritySource::Manual);
    }

    #[test]
    fn dokumen_saja_tanpa_label_llm() {
        let d = decide(None, DOKUMEN_URGENT);
        assert_eq!(d, PriorityDecision::DariDokumen(Priority::Urgent));
        assert_eq!(d.source(), PrioritySource::Dokumen);
    }

    #[test]
    fn tanpa_penanda_di_kedua_sisi_normal_tetapi_bukan_bukti_dokumen() {
        // Regresi: dulu kasus ini mengembalikan `Sepakat(Normal)`, yang sumbernya
        // `Dokumen` — dokumen tanpa label apa pun tercatat "prioritas terbaca dari
        // dokumen" dan menggelembungkan presisi deteksi di BAB 5.
        let d = decide(None, "No. PO : PO/2026/4");
        assert_eq!(d, PriorityDecision::TanpaPenanda);
        assert_eq!(d.priority(), Priority::Normal);
        assert_eq!(d.source(), PrioritySource::TidakDiketahui);
        assert!(!d.is_conflict());
        assert!(d.note().is_none());
    }

    #[test]
    fn parse_dan_display_konsisten_dengan_skema_database() {
        assert_eq!(Priority::parse("urgent"), Some(Priority::Urgent));
        assert_eq!(Priority::parse(" SEGERA "), Some(Priority::Urgent));
        assert_eq!(Priority::parse("normal"), Some(Priority::Normal));
        assert_eq!(Priority::parse("entah"), None);
        // Nilai yang ditulis ke DB harus bisa dibaca kembali (round-trip).
        for p in [Priority::Normal, Priority::Urgent] {
            assert_eq!(Priority::parse(p.as_str()), Some(p));
        }
        // Baris lama tanpa kolom prioritas tidak boleh tiba-tiba mendesak.
        assert_eq!(Priority::from_db_lenient(None), Priority::Normal);
        assert_eq!(Priority::from_db_lenient(Some("")), Priority::Normal);
    }

    #[test]
    fn sumber_prioritas_round_trip_lewat_database() {
        for s in [
            PrioritySource::Dokumen,
            PrioritySource::Manual,
            PrioritySource::Dataset,
        ] {
            assert_eq!(PrioritySource::from_db(s.to_db()), s);
        }
        assert_eq!(
            PrioritySource::from_db(None),
            PrioritySource::TidakDiketahui
        );
    }
}
