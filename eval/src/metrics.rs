//! Perhitungan metrik evaluasi per field.
//!
//! Definisi yang dipakai (harus konsisten dengan `docs/06` §3):
//!
//! - **TP** — nilai prediksi sama dengan ground truth (setelah normalisasi).
//! - **FP** — sistem memberi nilai, tetapi salah (termasuk halusinasi).
//! - **FN** — ground truth punya nilai, sistem memberi `null`.
//! - **TN** — keduanya kosong. Tidak masuk precision/recall, tetapi dilaporkan karena
//!   penting: sistem yang "menjawab null untuk semua" akan terlihat sempurna jika TN
//!   diabaikan.
//!
//! `precision = TP/(TP+FP)`, `recall = TP/(TP+FN)`, `F1 = 2PR/(P+R)`.
//!
//! Untuk nominal, perbandingan memakai toleransi rupiah (default Rp 1) karena dokumen
//! asli pun sering membulatkan. Untuk teks, perbandingan dilakukan pada bentuk
//! ternormalisasi (huruf kecil, spasi tunggal) agar perbedaan kapitalisasi tidak
//! dihitung sebagai kesalahan.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Satu pengamatan untuk satu field pada satu dokumen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    TruePositive,
    FalsePositive,
    FalseNegative,
    TrueNegative,
}

/// Akumulator statistik satu field.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FieldStats {
    pub field: String,
    pub tp: u64,
    pub fp: u64,
    pub fn_: u64,
    pub tn: u64,
    /// Jumlah skor keyakinan yang tercatat (untuk rata-rata).
    pub confidence_sum: f64,
    pub confidence_n: u64,
}

impl FieldStats {
    pub fn new(field: impl Into<String>) -> Self {
        FieldStats {
            field: field.into(),
            ..Default::default()
        }
    }

    pub fn add(&mut self, outcome: Outcome, confidence: Option<f64>) {
        match outcome {
            Outcome::TruePositive => self.tp += 1,
            Outcome::FalsePositive => self.fp += 1,
            Outcome::FalseNegative => self.fn_ += 1,
            Outcome::TrueNegative => self.tn += 1,
        }
        if let Some(c) = confidence {
            self.confidence_sum += c;
            self.confidence_n += 1;
        }
    }

    pub fn support(&self) -> u64 {
        self.tp + self.fn_
    }

    pub fn precision(&self) -> f64 {
        let d = self.tp + self.fp;
        if d == 0 {
            0.0
        } else {
            self.tp as f64 / d as f64
        }
    }

    pub fn recall(&self) -> f64 {
        let d = self.tp + self.fn_;
        if d == 0 {
            0.0
        } else {
            self.tp as f64 / d as f64
        }
    }

    pub fn f1(&self) -> f64 {
        let (p, r) = (self.precision(), self.recall());
        if p + r == 0.0 {
            0.0
        } else {
            2.0 * p * r / (p + r)
        }
    }

    /// Akurasi sederhana terhadap seluruh pengamatan (termasuk TN).
    pub fn accuracy(&self) -> f64 {
        let total = self.tp + self.fp + self.fn_ + self.tn;
        if total == 0 {
            0.0
        } else {
            self.tp as f64 / total as f64
        }
    }

    pub fn mean_confidence(&self) -> Option<f64> {
        if self.confidence_n == 0 {
            None
        } else {
            Some(self.confidence_sum / self.confidence_n as f64)
        }
    }
}

/// Kumpulan statistik seluruh field, dengan pengelompokan menurut jenis field.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    /// Statistik per jalur field yang sudah digeneralisasi (mis. `items[].unit_price`).
    pub fields: BTreeMap<String, FieldStats>,
    /// Jumlah dokumen yang dievaluasi.
    pub documents: u64,
    /// Dokumen yang seluruh field kritisnya benar.
    pub documents_exact: u64,
    /// Rata-rata skor dokumen dari sistem (bukan ground truth).
    pub document_score_sum: f64,
    /// Skor dokumen terendah/tertinggi yang diamati (`None` bila belum ada).
    /// Dipakai laporan untuk menunjukkan bahwa "200/200 auto-accept" punya rentang,
    /// bukan skor identik 1,000.
    pub document_score_min: Option<f64>,
    pub document_score_max: Option<f64>,
    /// Dokumen yang skornya < 1,0 — dasar kalimat "skor tidak sempurna".
    pub document_score_below_one: u64,
    /// Distribusi keputusan sistem.
    pub decisions: BTreeMap<String, u64>,
    /// Berapa kali sistem memberi auto-accept padahal ada kesalahan.
    pub auto_accept_but_wrong: u64,
    pub auto_accept_total: u64,
    /// --- Kualitas teks masukan (E1) ---
    /// Jumlah dokumen yang teks masukannya diukur CER/WER-nya.
    pub ocr_samples: u64,
    pub cer_sum: f64,
    pub wer_sum: f64,
    /// Asal teks masukan → jumlah dokumen (`text-layer`, `tesseract`, `synthetic`, ...).
    /// Wajib dilaporkan: F1 tidak bisa dibandingkan antar-percobaan bila sumber teksnya beda.
    pub ocr_sources: BTreeMap<String, u64>,
    /// Rata-rata kemiringan yang dikoreksi (derajat), bila preprocessing aktif.
    pub skew_sum: f64,
    pub skew_n: u64,
    /// --- Khasiat validasi (E5) ---
    /// Temuan kritis yang **seharusnya** muncul (dihitung dari validasi penuh).
    pub kritis_total: u64,
    /// Dokumen yang punya minimal satu temuan kritis.
    pub dokumen_dengan_kritis: u64,
    /// Temuan kritis yang **dibiarkan lolos** ke penyimpanan (0 bila validasi aktif).
    pub kritis_lolos: u64,
    /// Dokumen yang kesalahan aritmatikanya akan tersimpan tanpa validasi.
    pub dokumen_kritis_lolos: u64,
    /// Dokumen yang dilewati (berkas tidak terbaca / provider menolak). Dilaporkan agar
    /// penyebut metrik tidak tampak lebih besar daripada jumlah dokumen yang benar-benar diuji.
    pub skipped: u64,
    /// --- Deteksi prioritas mendesak (E7) ---
    /// Dokumen yang di ground truth **mendesak**.
    pub urgent_truth: u64,
    /// Dari jumlah itu, yang juga dinyatakan mendesak oleh sistem.
    pub urgent_detected: u64,
    /// Dokumen normal yang **salah** dinyatakan mendesak (alarm palsu).
    pub urgent_false: u64,
    /// Dokumen normal menurut ground truth.
    pub normal_truth: u64,
    /// Hubungan label prioritas LLM vs label yang terbaca di dokumen.
    pub priority_agree: u64,
    pub priority_conflict: u64,
}

impl Report {
    pub fn entry(&mut self, field: &str) -> &mut FieldStats {
        self.fields
            .entry(field.to_string())
            .or_insert_with(|| FieldStats::new(field))
    }

    pub fn sorted_fields(&self) -> Vec<&FieldStats> {
        let mut v: Vec<&FieldStats> = self.fields.values().collect();
        // urutkan: field kritis lebih dulu, lalu nama
        v.sort_by(|a, b| {
            let ka = po_core::confidence::is_critical_field(&a.field);
            let kb = po_core::confidence::is_critical_field(&b.field);
            kb.cmp(&ka).then_with(|| a.field.cmp(&b.field))
        });
        v
    }

    /// Rata-rata CER (0.0 bila tidak ada sampel).
    pub fn mean_cer(&self) -> f64 {
        if self.ocr_samples == 0 {
            0.0
        } else {
            self.cer_sum / self.ocr_samples as f64
        }
    }

    /// Rata-rata WER (0.0 bila tidak ada sampel).
    pub fn mean_wer(&self) -> f64 {
        if self.ocr_samples == 0 {
            0.0
        } else {
            self.wer_sum / self.ocr_samples as f64
        }
    }

    /// Rata-rata kemiringan yang dikoreksi. `None` bila preprocessing tidak dijalankan —
    /// nol derajat berarti "tidak miring", bukan "tidak diukur".
    pub fn mean_skew(&self) -> Option<f64> {
        if self.skew_n == 0 {
            None
        } else {
            Some(self.skew_sum / self.skew_n as f64)
        }
    }

    /// Persentase temuan kritis yang tertahan validasi. `None` bila tidak ada temuan kritis
    /// sama sekali — artinya "tidak ada yang perlu ditahan", bukan "validasi sempurna".
    pub fn blocking_rate(&self) -> Option<f64> {
        if self.kritis_total == 0 {
            None
        } else {
            Some(1.0 - self.kritis_lolos as f64 / self.kritis_total as f64)
        }
    }

    /// Rata-rata F1 tertimbang jumlah pengamatan (gambaran keseluruhan).
    pub fn macro_f1(&self) -> f64 {
        let vals: Vec<f64> = self.fields.values().map(|f| f.f1()).collect();
        if vals.is_empty() {
            0.0
        } else {
            vals.iter().sum::<f64>() / vals.len() as f64
        }
    }

    pub fn micro_f1(&self) -> f64 {
        let tp: u64 = self.fields.values().map(|f| f.tp).sum();
        let fp: u64 = self.fields.values().map(|f| f.fp).sum();
        let fn_: u64 = self.fields.values().map(|f| f.fn_).sum();
        let p = if tp + fp == 0 {
            0.0
        } else {
            tp as f64 / (tp + fp) as f64
        };
        let r = if tp + fn_ == 0 {
            0.0
        } else {
            tp as f64 / (tp + fn_) as f64
        };
        if p + r == 0.0 {
            0.0
        } else {
            2.0 * p * r / (p + r)
        }
    }

    /// Presisi "auto-accept": dari semua field yang sistem terima otomatis, berapa yang benar.
    ///
    /// Ini metrik paling penting secara praktis — menjawab "seberapa aman mempercayai
    /// sistem tanpa memeriksa?" dan merupakan inti eksperimen E6 (kalibrasi confidence).
    pub fn auto_accept_precision(&self) -> f64 {
        if self.auto_accept_total == 0 {
            0.0
        } else {
            (self.auto_accept_total - self.auto_accept_but_wrong) as f64
                / self.auto_accept_total as f64
        }
    }

    /// Recall deteksi dokumen mendesak. `None` bila dataset tidak punya dokumen mendesak —
    /// "tidak ada yang perlu dideteksi" bukan "deteksi sempurna".
    pub fn urgent_recall(&self) -> Option<f64> {
        if self.urgent_truth == 0 {
            None
        } else {
            Some(self.urgent_detected as f64 / self.urgent_truth as f64)
        }
    }

    /// Presisi deteksi: dari semua dokumen yang **disebut** sistem mendesak, berapa yang
    /// memang mendesak menurut ground truth.
    pub fn urgent_precision(&self) -> Option<f64> {
        let disebut = self.urgent_detected + self.urgent_false;
        if disebut == 0 {
            None
        } else {
            Some(self.urgent_detected as f64 / disebut as f64)
        }
    }

    /// Akurasi biner deteksi prioritas atas seluruh dokumen yang dibandingkan.
    pub fn urgent_accuracy(&self) -> Option<f64> {
        let total = self.urgent_truth + self.normal_truth;
        if total == 0 {
            None
        } else {
            Some(
                (self.urgent_detected + (self.normal_truth - self.urgent_false)) as f64
                    / total as f64,
            )
        }
    }

    /// Catat satu skor dokumen (min/max/jumlah < 1,0 sekaligus, agar tidak ada pemanggil
    /// yang memperbarui rata-rata tetapi lupa rentangnya).
    pub fn note_document_score(&mut self, score: f64) {
        self.document_score_sum += score;
        self.document_score_min = Some(self.document_score_min.map_or(score, |m| m.min(score)));
        self.document_score_max = Some(self.document_score_max.map_or(score, |m| m.max(score)));
        if score < 1.0 {
            self.document_score_below_one += 1;
        }
    }

    pub fn document_success_rate(&self) -> f64 {
        if self.documents == 0 {
            0.0
        } else {
            self.documents_exact as f64 / self.documents as f64
        }
    }
}

#[cfg(test)]
mod tests_prioritas {
    use super::Report;

    #[test]
    fn recall_dan_presisi_prioritas_dihitung_dari_penyebut_yang_benar() {
        let mut r = Report::default();
        r.urgent_truth = 10;
        r.urgent_detected = 8; // 8 dari 10 dokumen mendesak ditemukan
        r.urgent_false = 2; // 2 dokumen normal disebut mendesak
        r.normal_truth = 30; // 28 sisanya benar disebut normal

        assert_eq!(r.urgent_recall(), Some(0.8));
        // Presisi memakai penyebut "yang disebut sistem mendesak" (8+2), bukan 10.
        assert_eq!(r.urgent_precision(), Some(0.8));
        assert_eq!(r.urgent_accuracy(), Some(0.9));
    }

    #[test]
    fn dataset_tanpa_dokumen_mendesak_tidak_menghasilkan_recall_sempurna() {
        // Regresi halus: 0/0 harus `None`, bukan 1.0. Kalau tidak, dataset yang tidak
        // punya satu pun dokumen mendesak akan menampilkan "recall 100%".
        let r = Report::default();
        assert_eq!(r.urgent_recall(), None);
        assert_eq!(r.urgent_precision(), None);
        assert_eq!(r.urgent_accuracy(), None);
    }
}

/// Generalisasi jalur field: `items[3].unit_price` → `items[].unit_price`.
///
/// Tanpa generalisasi, setiap nomor baris menjadi field sendiri dan tabel BAB 5
/// tidak terbaca.
pub fn generalize_field_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        match rest[start..].find(']') {
            Some(end) => {
                out.push_str("[]");
                rest = &rest[start + end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Nilai yang dibandingkan, sudah ternormalisasi ke bentuk yang bisa dipersamakan.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Missing,
    Text(String),
    Number(i64),
    Real(f64),
}

impl Value {
    pub fn text(s: Option<&str>) -> Self {
        match s.map(normalize_text) {
            Some(t) if !t.is_empty() => Value::Text(t),
            _ => Value::Missing,
        }
    }

    pub fn number(v: Option<i64>) -> Self {
        v.map(Value::Number).unwrap_or(Value::Missing)
    }

    /// Seperti [`Value::number`], tetapi **nol dianggap kosong**.
    ///
    /// Hanya untuk field opsional yang nol memang berarti "tidak ada": `discount` dan
    /// `shipping`. Normalisasi PO mengisi keduanya dengan `Rupiah::ZERO` ketika dokumen
    /// tidak menyebutkannya, sehingga membandingkannya apa adanya menghitung
    /// "sistem tidak menyebut, dokumen tidak menyebut" sebagai **FalseNegative** — bukan
    /// salah ekstraksi, hanya dua-duanya kosong. Di E0 itu menyumbang 91 dari 273 FN
    /// dan menyeret F1 dua field ke 0.000.
    ///
    /// Jangan pakai untuk field yang nol adalah nilai sah (mis. `items[].qty`).
    pub fn number_opsional(v: Option<i64>) -> Self {
        match v {
            Some(0) | None => Value::Missing,
            other => Value::number(other),
        }
    }

    pub fn real(v: Option<f64>) -> Self {
        v.map(Value::Real).unwrap_or(Value::Missing)
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Value::Missing)
    }
}

/// Normalisasi teks untuk perbandingan: huruf kecil, spasi tunggal, tanpa tanda baca tepi.
pub fn normalize_text(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_matches(|c: char| c == '.' || c == ',' || c == ';')
        .to_string()
}

/// Bandingkan prediksi dengan ground truth.
///
/// `tolerance` hanya berlaku untuk angka; `None` = perbandingan tepat.
pub fn compare(pred: &Value, truth: &Value, tolerance: Option<f64>) -> Outcome {
    match (pred.is_missing(), truth.is_missing()) {
        (true, true) => Outcome::TrueNegative,
        (true, false) => Outcome::FalseNegative,
        (false, true) => Outcome::FalsePositive, // sistem mengisi field yang seharusnya kosong
        (false, false) => {
            let same = match (pred, truth) {
                (Value::Number(a), Value::Number(b)) => match tolerance {
                    Some(t) => ((a - b).abs() as f64) <= t,
                    None => a == b,
                },
                (Value::Real(a), Value::Real(b)) => match tolerance {
                    Some(t) => (a - b).abs() <= t,
                    None => (a - b).abs() < 1e-9,
                },
                (Value::Text(a), Value::Text(b)) => a == b,
                // tipe berbeda (mis. teks vs angka) dianggap salah
                _ => false,
            };
            if same {
                Outcome::TruePositive
            } else {
                Outcome::FalsePositive
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generalisasi_jalur_field() {
        assert_eq!(
            generalize_field_path("items[3].unit_price"),
            "items[].unit_price"
        );
        assert_eq!(
            generalize_field_path("items[12].line_total"),
            "items[].line_total"
        );
        assert_eq!(generalize_field_path("total_amount"), "total_amount");
        assert_eq!(generalize_field_path("items[0]"), "items[]");
        // input rusak tidak panic
        assert_eq!(generalize_field_path("items[3"), "items[3");
    }

    #[test]
    fn outcome_dasar() {
        assert_eq!(
            compare(&Value::Number(100), &Value::Number(100), Some(0.0)),
            Outcome::TruePositive
        );
        assert_eq!(
            compare(&Value::Number(100), &Value::Number(101), Some(0.0)),
            Outcome::FalsePositive
        );
        assert_eq!(
            compare(&Value::Number(100), &Value::Number(101), Some(1.0)),
            Outcome::TruePositive
        );
    }

    #[test]
    fn nilai_kosong_dibedakan_dengan_benar() {
        assert_eq!(
            compare(&Value::Missing, &Value::Missing, None),
            Outcome::TrueNegative
        );
        assert_eq!(
            compare(&Value::Missing, &Value::Number(5), None),
            Outcome::FalseNegative
        );
        assert_eq!(
            compare(&Value::Number(5), &Value::Missing, None),
            Outcome::FalsePositive
        );
    }

    #[test]
    fn nol_pada_field_opsional_dihitung_kosong() {
        // Kasus E0: dokumen tidak menyebut ongkir, sistem juga tidak. Dulu ini
        // FalseNegative (prediksi absen, ground truth 0) → membengkakkan FN dan
        // membuat presisi field 0.000 padahal tak ada yang salah dikutip.
        assert_eq!(
            compare(
                &Value::number_opsional(None),
                &Value::number_opsional(Some(0)),
                Some(1.0)
            ),
            Outcome::TrueNegative
        );
        assert_eq!(
            compare(
                &Value::number_opsional(Some(0)),
                &Value::number_opsional(Some(0)),
                Some(1.0)
            ),
            Outcome::TrueNegative
        );
        // Nilai nyata tetap dibandingkan seperti biasa.
        assert_eq!(
            compare(
                &Value::number_opsional(None),
                &Value::number_opsional(Some(167_000)),
                Some(1.0)
            ),
            Outcome::FalseNegative
        );
        assert_eq!(
            compare(
                &Value::number_opsional(Some(167_000)),
                &Value::number_opsional(Some(167_000)),
                Some(1.0)
            ),
            Outcome::TruePositive
        );
    }

    #[test]
    fn teks_dinormalisasi_sebelum_dibandingkan() {
        let a = Value::text(Some("PT  SINAR  ABADI TEKNIK"));
        let b = Value::text(Some("pt sinar abadi teknik"));
        assert_eq!(compare(&a, &b, None), Outcome::TruePositive);

        let c = Value::text(Some("PT Sinar Abadi Teknik."));
        assert_eq!(compare(&c, &b, None), Outcome::TruePositive);
    }

    #[test]
    fn tipe_berbeda_dihitung_salah() {
        assert_eq!(
            compare(&Value::Text("100".into()), &Value::Number(100), None),
            Outcome::FalsePositive
        );
    }

    #[test]
    fn statistik_dan_f1() {
        let mut s = FieldStats::new("total_amount");
        for _ in 0..8 {
            s.add(Outcome::TruePositive, Some(0.9));
        }
        for _ in 0..1 {
            s.add(Outcome::FalsePositive, Some(0.8));
        }
        for _ in 0..1 {
            s.add(Outcome::FalseNegative, Some(0.4));
        }
        assert_eq!(s.support(), 9);
        assert!((s.precision() - 8.0 / 9.0).abs() < 1e-9);
        assert!((s.recall() - 8.0 / 9.0).abs() < 1e-9);
        assert!((s.f1() - 8.0 / 9.0).abs() < 1e-9);
        // Rata-rata keyakinan mencakup SEMUA pengamatan yang punya skor (10), bukan hanya
        // yang benar: (8·0,9 + 0,8 + 0,4)/10 = 0,84. Angka 0,86 pada versi sebelumnya salah
        // hitung dan baru tertangkap saat test dijalankan.
        assert!((s.mean_confidence().unwrap() - 0.84).abs() < 1e-9);
    }

    #[test]
    fn pembagian_nol_tidak_nan() {
        let s = FieldStats::new("x");
        assert_eq!(s.precision(), 0.0);
        assert_eq!(s.recall(), 0.0);
        assert_eq!(s.f1(), 0.0);
        assert_eq!(s.mean_confidence(), None);
    }

    #[test]
    fn mikro_dan_makro_berbeda_sesuai_definisi() {
        let mut r = Report::default();
        r.entry("a").add(Outcome::TruePositive, None);
        r.entry("a").add(Outcome::TruePositive, None);
        r.entry("b").add(Outcome::TruePositive, None);
        r.entry("b").add(Outcome::FalsePositive, None);

        // a: F1=1.0 ; b: P=0.5,R=1.0 → F1=0.667 ; makro=(1+0.667)/2
        assert!((r.macro_f1() - (1.0 + 2.0 * 0.5 / 1.5) / 2.0).abs() < 1e-9);
        // mikro: TP=3, FP=1, FN=0 → P=0.75, R=1 → F1=0.857
        assert!((r.micro_f1() - 2.0 * 0.75 / 1.75).abs() < 1e-9);
    }

    #[test]
    fn presisi_auto_accept() {
        let mut r = Report {
            auto_accept_total: 10,
            auto_accept_but_wrong: 1,
            ..Default::default()
        };
        assert!((r.auto_accept_precision() - 0.9).abs() < 1e-9);
        r.auto_accept_total = 0;
        assert_eq!(r.auto_accept_precision(), 0.0);
    }

    #[test]
    fn urutan_field_kritis_di_depan() {
        let mut r = Report::default();
        r.entry("notes").add(Outcome::TruePositive, None);
        r.entry("total_amount").add(Outcome::TruePositive, None);
        let sorted = r.sorted_fields();
        assert_eq!(sorted[0].field, "total_amount");
    }

    #[test]
    fn tingkat_keberhasilan_dokumen() {
        let mut r = Report {
            documents: 4,
            documents_exact: 3,
            ..Default::default()
        };
        assert!((r.document_success_rate() - 0.75).abs() < 1e-9);
        r.documents = 0;
        assert_eq!(r.document_success_rate(), 0.0);
    }
}
