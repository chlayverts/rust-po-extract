//! Uji ketahanan berkas (**E6**) — dipakai biner `eval` dan CLI `po-app`.
//!
//! ## Mengapa uji ini penting dan bukan sekadar formalitas
//!
//! Eksperimen E1–E5 mengukur akurasi pada berkas **yang wajar**. E6 menjawab pertanyaan
//! yang berbeda: *apa yang terjadi saat operator mengunggah berkas yang salah?*
//!
//! Sistem yang baik tidak “berhasil” mengekstraksi berkas rusak — sistem yang baik
//! **menolaknya dengan pesan yang dapat ditindaklanjuti**, tanpa panik dan tanpa
//! menyimpan data sampah. Karena itu setiap kasus di sini punya tiga hal:
//!
//! 1. berkas uji yang dibangkitkan sendiri (deterministik, tanpa biner PDF eksternal);
//! 2. harapan perilaku (`Accepted` atau `Rejected`);
//! 3. pesan yang diuji isinya — pengguna harus tahu apa yang harus dilakukan.
//!
//! ## Batas yang jujur
//!
//! Berkas keras (PDF 20 halaman sungguhan) **tidak** dibangkitkan di sini karena modul ini
//! sengaja tidak menulis PDF valid; itu tugas `po-ocr`, bukan `po-core`. Yang diuji adalah
//! **logika pemeriksaan awal** yang berjalan sebelum OCR/LLM dipanggil.

use std::path::Path;

/// Batas ukuran berkas unggahan. Sama dengan batas halaman unggah web
/// (`po-app::web::handlers::upload::MAX_BYTES`).
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Batas jumlah halaman yang diproses. Lebih dari ini, operator diminta memisahkan berkas.
pub const MAX_PAGES: u32 = 15;

/// Hasil pemeriksaan awal sebuah berkas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precheck {
    /// Berkas lolos pemeriksaan dan boleh masuk pipeline.
    Accepted {
        /// Jenis isi yang terdeteksi (`pdf`, `png`, `jpeg`).
        kind: &'static str,
        /// Peringatan yang tidak menghentikan pemrosesan (mis. berkas besar).
        notes: Vec<String>,
    },
    /// Berkas ditolak sebelum OCR/LLM dipanggil.
    Rejected {
        /// Kode singkat yang stabil (dipakai di laporan & test).
        code: &'static str,
        /// Pesan untuk operator — harus menjelaskan langkah perbaikan.
        message: String,
    },
}

impl Precheck {
    pub fn accepted(&self) -> bool {
        matches!(self, Precheck::Accepted { .. })
    }

    pub fn code(&self) -> &'static str {
        match self {
            Precheck::Accepted { .. } => "ok",
            Precheck::Rejected { code, .. } => code,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Precheck::Accepted { notes, .. } => notes.join("; "),
            Precheck::Rejected { message, .. } => message.clone(),
        }
    }
}

/// Periksa berkas dari isinya (tanpa membuka pipeline).
pub fn precheck_bytes(name: &str, bytes: &[u8]) -> Precheck {
    if bytes.is_empty() {
        return Precheck::Rejected {
            code: "E6-EMPTY",
            message: "Berkas kosong (0 byte). Periksa hasil pindai/ekspor ulang.".into(),
        };
    }

    if bytes.len() > MAX_FILE_BYTES {
        return Precheck::Rejected {
            code: "E6-TOO-LARGE",
            message: format!(
                "Berkas {} MB melebihi batas {} MB. Kecilkan resolusi atau pisahkan halaman.",
                bytes.len() / (1024 * 1024),
                MAX_FILE_BYTES / (1024 * 1024)
            ),
        };
    }

    let kind = match sniff_kind(bytes) {
        Some(k) => k,
        None => {
            return Precheck::Rejected {
                code: "E6-UNKNOWN-TYPE",
                message: format!(
                    "'{name}' bukan PDF/PNG/JPEG yang dikenali. Ekspor ulang dari sumber aslinya."
                ),
            }
        }
    };

    let mut notes = Vec::new();

    // PDF terenkripsi: penanda `/Encrypt` di trailer. Tanpa ini, kegagalan baru muncul
    // jauh di dalam pipeline dengan pesan yang membingungkan.
    if kind == "pdf" && looks_encrypted_pdf(bytes) {
        return Precheck::Rejected {
            code: "E6-ENCRYPTED",
            message: "PDF terproteksi kata sandi. Buka di pembaca PDF, lalu simpan ulang \
                      sebagai salinan tanpa proteksi."
                .into(),
        };
    }

    // PDF tanpa penanda akhir (`%%EOF`) hampir selalu hasil unduhan terpotong.
    if kind == "pdf" && !bytes.windows(5).any(|w| w == b"%%EOF") {
        notes.push("tidak ada penanda akhir PDF (%%EOF) — kemungkinan unduhan terpotong".into());
    }

    // Berkas kecil hampir pasti tidak memuat tabel PO yang terbaca.
    if bytes.len() < 8 * 1024 {
        notes.push(format!(
            "berkas sangat kecil ({} KB); teks kemungkinan tidak terbaca",
            bytes.len() / 1024
        ));
    }

    Precheck::Accepted { kind, notes }
}

/// Periksa berkas dari disk. Galat I/O menghasilkan `Rejected`, bukan panic.
pub fn precheck_path(path: &Path) -> Precheck {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("berkas");

    match std::fs::read(path) {
        Ok(bytes) => precheck_bytes(name, &bytes),
        Err(e) => Precheck::Rejected {
            code: "E6-UNREADABLE",
            message: format!("'{name}' tidak dapat dibaca: {e}"),
        },
    }
}

/// Deteksi jenis dari **isi**, bukan ekstensi. Ekstensi mudah dipalsukan.
pub fn sniff_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF") {
        return Some("pdf");
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpeg");
    }
    None
}

/// Cari penanda enkripsi PDF.
///
/// Pencarian dilakukan pada 8 KB terakhir saja: trailer PDF selalu di ujung berkas, dan
/// memindai seluruh berkas 20 MB untuk lima huruf adalah pemborosan.
fn looks_encrypted_pdf(bytes: &[u8]) -> bool {
    let start = bytes.len().saturating_sub(8192);
    let tail = &bytes[start..];
    tail.windows(8).any(|w| w == b"/Encrypt")
}

/// Periksa jumlah halaman hasil rasterisasi; `None` berarti tidak diketahui (bukan galat).
pub fn check_page_count(pages: Option<u32>) -> Precheck {
    match pages {
        Some(n) if n > MAX_PAGES => Precheck::Rejected {
            code: "E6-TOO-MANY-PAGES",
            message: format!(
                "Berkas {n} halaman melebihi batas {MAX_PAGES} halaman. Pisahkan menjadi beberapa berkas."
            ),
        },
        _ => Precheck::Accepted {
            kind: "pdf",
            notes: Vec::new(),
        },
    }
}

/// Ambang minimal panjang teks OCR agar dianggap layak diproses.
///
/// Didefinisikan di sini — bukan di `po-ocr` — karena tiga lapisan membutuhkannya
/// (pemeriksaan awal, pipeline, laporan evaluasi), sedangkan `po-core` adalah lapisan
/// paling bawah dan tidak boleh bergantung pada `po-ocr`.
pub const MIN_USABLE_CHARS: usize = 40;

/// Pesan saran saat teks OCR terlalu pendek (ambang [`MIN_USABLE_CHARS`]).
///
/// Dipisahkan dari pipeline agar pesan yang dilihat operator seragam di CLI dan web.
pub fn short_text_advice(chars: usize) -> String {
    format!(
        "Hanya {chars} karakter terbaca (minimal {}). Saran: pindai ulang 300 dpi, \
         luruskan dokumen, atau pastikan berkas bukan hasil foto buram.",
        MIN_USABLE_CHARS
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf_palsu(ukuran: usize) -> Vec<u8> {
        let mut v = b"%PDF-1.4\n".to_vec();
        v.resize(ukuran.saturating_sub(5), b' ');
        v.extend_from_slice(b"%%EOF");
        v
    }

    #[test]
    fn berkas_kosong_ditolak_dengan_kode_stabil() {
        let r = precheck_bytes("kosong.pdf", b"");
        assert!(!r.accepted());
        assert_eq!(r.code(), "E6-EMPTY");
        assert!(r.message().contains("0 byte"));
    }

    #[test]
    fn berkas_terlalu_besar_ditolak() {
        let besar = vec![0u8; MAX_FILE_BYTES + 1];
        // walau isinya bukan PDF, batas ukuran diperiksa lebih dulu
        let r = precheck_bytes("besar.pdf", &besar);
        assert_eq!(r.code(), "E6-TOO-LARGE");
        assert!(r.message().contains("melebihi batas"));
    }

    #[test]
    fn jenis_tidak_dikenal_ditolak() {
        let r = precheck_bytes("catatan.docx", b"PK\x03\x04 isi zip");
        assert_eq!(r.code(), "E6-UNKNOWN-TYPE");
        assert!(r.message().contains("Ekspor ulang"));
    }

    #[test]
    fn ekstensi_menyesatkan_tidak_menipu() {
        // Nama .pdf tetapi isinya PNG → diterima sebagai PNG, bukan sebagai PDF rusak.
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.resize(64 * 1024, 0);
        let r = precheck_bytes("dokumen.pdf", &png);
        match r {
            Precheck::Accepted { kind, .. } => assert_eq!(kind, "png"),
            other => panic!("harus diterima sebagai png, dapat {other:?}"),
        }
    }

    #[test]
    fn pdf_terenkripsi_ditolak_sebelum_pipeline() {
        let mut v = b"%PDF-1.7\n1 0 obj\n<< /Filter /Standard >>\n".to_vec();
        v.extend_from_slice(b"trailer\n<< /Encrypt 4 0 R >>\n%%EOF");
        let r = precheck_bytes("rahasia.pdf", &v);
        assert_eq!(r.code(), "E6-ENCRYPTED");
        assert!(r.message().contains("simpan ulang"));
    }

    #[test]
    fn pdf_terpotong_diberi_catatan_bukan_ditolak() {
        let mut v = b"%PDF-1.4\n".to_vec();
        v.resize(200 * 1024, b' ');
        let r = precheck_bytes("terpotong.pdf", &v);
        assert!(
            r.accepted(),
            "PDF tanpa EOF tetap dicoba, operator diberi tahu"
        );
        assert!(r.message().contains("%%EOF"));
    }

    #[test]
    fn pdf_normal_diterima_tanpa_catatan() {
        let r = precheck_bytes("normal.pdf", &pdf_palsu(200 * 1024));
        assert!(r.accepted());
        assert_eq!(r.code(), "ok");
        assert!(matches!(r, Precheck::Accepted { kind: "pdf", .. }));
        assert!(
            r.message().is_empty(),
            "tidak ada peringatan yang mengganggu"
        );
    }

    #[test]
    fn berkas_kecil_diberi_peringatan() {
        let r = precheck_bytes("kecil.pdf", &pdf_palsu(3 * 1024));
        assert!(r.accepted());
        assert!(r.message().contains("sangat kecil"));
    }

    #[test]
    fn jumlah_halaman_dibatasi() {
        assert_eq!(check_page_count(Some(MAX_PAGES)).code(), "ok");
        let r = check_page_count(Some(MAX_PAGES + 1));
        assert_eq!(r.code(), "E6-TOO-MANY-PAGES");
        // Tidak diketahui bukan alasan menolak.
        assert!(check_page_count(None).accepted());
    }

    #[test]
    fn saran_teks_pendek_menyebut_ambang_dan_langkah() {
        let s = short_text_advice(12);
        assert!(s.contains("12 karakter"));
        assert!(s.contains(&MIN_USABLE_CHARS.to_string()));
        assert!(s.contains("300 dpi"));
    }

    #[test]
    fn berkas_tidak_ada_tidak_panic() {
        let r = precheck_path(Path::new("/tidak/ada/berkas.pdf"));
        assert_eq!(r.code(), "E6-UNREADABLE");
    }
}
