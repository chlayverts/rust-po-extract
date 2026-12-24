//! # po-ocr
//!
//! Lapisan OCR. Tiga tanggung jawab, sengaja dipisah:
//!
//! 1. **Jenis data** ([`OcrResult`], [`Word`]) — hasil yang dibutuhkan lapisan LLM dan
//!    antarmuka (teks + kotak pembatas untuk *highlight* di halaman review).
//! 2. **Mesin** ([`OcrEngine`]) — implementasi nyata ([`TesseractEngine`], di balik feature
//!    `tesseract`) dan implementasi uji ([`MockOcrEngine`], selalu tersedia).
//! 3. **Penanganan PDF** ([`pdf`]) — PDF digital dibaca langsung (`pdftotext`), hanya
//!    halaman yang benar-benar hasil scan yang dirasterisasi lalu di-OCR.
//! 4. **Preprocessing citra** ([`preprocess`]) — grayscale, regang kontras, deskew, ambang
//!    Otsu (tahap [4] `docs/02`). Tanpa dependensi pustaka citra eksternal.
//!
//! ## Mengapa Tesseract bersifat opsional
//!
//! Binding `leptess` membutuhkan `libtesseract`, `libleptonica`, dan `clang` pada mesin
//! build. Tanpa feature flag, `cargo test` akan gagal di laptop penguji yang belum
//! memasang pustaka itu — padahal 90% pengujian tidak membutuhkan OCR sungguhan.
//! Karena itu OCR asli diisolasi di fitur `tesseract`, sementara seluruh pipeline diuji
//! dengan [`MockOcrEngine`] yang deterministik.
#![forbid(unsafe_code)]

pub mod mock;
pub mod pdf;
pub mod preprocess;

#[cfg(feature = "tesseract")]
pub mod tesseract;

use std::path::Path;

use async_trait::async_trait;

/// Satu kata hasil OCR beserta keyakinan dan kotak pembatasnya.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// Keyakinan 0.0–1.0 (dari Tesseract 0–100, sudah dinormalisasi).
    pub conf: f32,
    /// `(x0, y0, x1, y1)` dalam piksel gambar.
    pub bbox: (f32, f32, f32, f32),
}

/// Hasil OCR satu halaman.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrResult {
    /// Teks utuh halaman (sudah dirapikan spasinya).
    pub text: String,
    /// Rata-rata keyakinan kata (0.0–1.0). `None` bila mesin tidak memberi keyakinan.
    pub mean_confidence: Option<f32>,
    pub words: Vec<Word>,
    /// Jumlah halaman yang diproses (PDF multi-halaman dijumlahkan).
    pub page_count: u32,
}

impl OcrResult {
    /// Hasil kosong — dipakai saat berkas tidak terbaca sama sekali.
    pub fn empty() -> Self {
        OcrResult {
            text: String::new(),
            mean_confidence: None,
            words: Vec::new(),
            page_count: 0,
        }
    }

    /// Bangun hasil dari teks saja (tanpa kotak pembatas).
    pub fn from_text(text: impl Into<String>, mean_confidence: Option<f32>) -> Self {
        OcrResult {
            text: text.into(),
            mean_confidence,
            words: Vec::new(),
            page_count: 1,
        }
    }

    /// Apakah teks cukup panjang untuk diteruskan ke LLM?
    ///
    /// Ambang 40 karakter dipakai konsisten di seluruh sistem (lihat `docs/02` tahap [5]):
    /// di bawah itu, dokumen hampir pasti buram/terpotong, dan meneruskannya hanya akan
    /// membuat LLM mengarang nilai.
    pub fn is_usable(&self) -> bool {
        self.text.trim().chars().count() >= MIN_USABLE_CHARS
    }

    /// Jumlah karakter pada teks yang sudah di-trim.
    pub fn char_count(&self) -> usize {
        self.text.trim().chars().count()
    }
}

/// Ambang minimal panjang teks OCR agar dianggap layak diproses.
///
/// Nilainya tinggal di `po_core::robustness` (lapisan paling bawah) lalu di-reekspor di sini
/// agar pemanggil lama (`po_ocr::MIN_USABLE_CHARS`) tetap berjalan tanpa perubahan, sementara
/// `po-core` tidak perlu bergantung pada `po-ocr` (yang akan menjadi siklus crate).
pub use po_core::robustness::MIN_USABLE_CHARS;

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("berkas tidak ditemukan: {0}")]
    NotFound(String),

    #[error("format berkas tidak didukung: {0}")]
    Unsupported(String),

    #[error("teks OCR terlalu pendek ({chars} karakter, minimal {min})")]
    TooShort { chars: usize, min: usize },

    #[error("alat eksternal '{tool}' tidak tersedia: {hint}")]
    ToolMissing { tool: String, hint: String },

    #[error("alat eksternal '{tool}' gagal: {message}")]
    ToolFailed { tool: String, message: String },

    #[error("mesin OCR belum disiapkan: {0}")]
    NotConfigured(String),

    #[error("kesalahan I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Antarmuka mesin OCR.
///
/// `Send + Sync` wajib karena engine disimpan di state Axum dan dipakai lintas task.
#[async_trait]
pub trait OcrEngine: Send + Sync {
    /// Nama mesin untuk dicatat di `extraction_jobs.ocr_engine` (jejak audit).
    fn name(&self) -> &str;

    /// Kenali teks dari satu berkas gambar (PNG/JPG) — bukan PDF.
    ///
    /// Implementasi Tesseract memanggil `spawn_blocking` karena pustaka native bersifat
    /// sinkron; tanpa itu seluruh async runtime bisa berhenti.
    async fn recognize(&self, image_path: &Path) -> Result<OcrResult, OcrError>;
}

/// Pilih mesin OCR berdasarkan konfigurasi.
///
/// - `OCR_ENGINE=mock` → [`MockOcrEngine`] (selalu tersedia, deterministik)
/// - `OCR_ENGINE=tesseract` → [`TesseractEngine`] (butuh build dengan `--features tesseract`)
pub fn engine_from_env() -> Result<Box<dyn OcrEngine>, OcrError> {
    let choice = std::env::var("OCR_ENGINE").unwrap_or_else(|_| "mock".to_string());
    engine_from_config(&choice, std::env::var("TESSDATA_PREFIX").ok().as_deref())
}

/// Varian [`engine_from_env`] yang bisa diuji tanpa mengubah environment proses
/// (mengubah env di unit test bersifat global dan membuat test saling mengganggu).
pub fn engine_from_config(
    choice: &str,
    tessdata: Option<&str>,
) -> Result<Box<dyn OcrEngine>, OcrError> {
    match choice {
        "mock" => Ok(Box::new(mock::MockOcrEngine::from_env())),
        "tesseract" | "tess" => {
            #[cfg(feature = "tesseract")]
            {
                Ok(Box::new(tesseract::TesseractEngine::new(tessdata)?))
            }
            #[cfg(not(feature = "tesseract"))]
            {
                let _ = tessdata;
                Err(OcrError::NotConfigured(
                    "binari ini dibangun tanpa feature `tesseract`. Jalankan: \
                     cargo run --features tesseract (butuh libtesseract + ind.traineddata)"
                        .into(),
                ))
            }
        }
        other => Err(OcrError::NotConfigured(format!(
            "OCR_ENGINE='{other}' tidak dikenal (pilihan: mock | tesseract)"
        ))),
    }
}

/// Daftar ekstensi yang dikenali sebagai gambar.
pub const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];

/// Apakah berkas ini gambar yang bisa langsung di-OCR?
pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Apakah berkas ini PDF?
pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn teks_pendek_tidak_layak() {
        let r = OcrResult::from_text("PO", None);
        assert!(!r.is_usable());
        assert_eq!(r.char_count(), 2);
    }

    #[test]
    fn teks_cukup_panjang_layak() {
        // Ambang `MIN_USABLE_CHARS` = 40 karakter, jadi contoh harus **di atas** ambang itu:
        // "PURCHASE ORDER No. PO : PO/2026/00123" hanya 37 karakter dan justru menguji
        // sebaliknya. Teks di bawah ini menyerupai hasil OCR satu halaman PO utuh.
        let teks = "PURCHASE ORDER No. PO : PO/2026/00123\nSupplier: PT Sinar Abadi Teknik\n\
                    Total: Rp 1.110.000";
        assert!(
            teks.chars().count() > MIN_USABLE_CHARS,
            "contoh harus di atas ambang"
        );
        let r = OcrResult::from_text(teks, None);
        assert!(r.is_usable());
    }

    #[test]
    fn teks_tepat_di_bawah_ambang_tidak_layak() {
        // Batas harus tepat: 39 karakter tidak layak, 40 layak. Tanpa test ini ambang bisa
        // berubah (mis. `>=` menjadi `>`) tanpa ada yang menangkap.
        let tepat = "a".repeat(MIN_USABLE_CHARS - 1);
        assert!(!OcrResult::from_text(&tepat, None).is_usable());
        let pas = "a".repeat(MIN_USABLE_CHARS);
        assert!(OcrResult::from_text(&pas, None).is_usable());
    }

    #[test]
    fn spasi_saja_tidak_layak() {
        let r = OcrResult::from_text("          \n\n     ", Some(0.0));
        assert!(!r.is_usable());
        assert_eq!(r.char_count(), 0);
    }

    #[test]
    fn hasil_kosong() {
        let r = OcrResult::empty();
        assert!(!r.is_usable());
        assert_eq!(r.page_count, 0);
        assert!(r.words.is_empty());
    }

    #[test]
    fn deteksi_jenis_berkas() {
        assert!(is_image(&PathBuf::from("/tmp/a.png")));
        assert!(is_image(&PathBuf::from("/tmp/a.JPG")));
        assert!(!is_image(&PathBuf::from("/tmp/a.pdf")));
        assert!(!is_image(&PathBuf::from("/tmp/a.txt")));
        assert!(is_pdf(&PathBuf::from("/tmp/a.PDF")));
        assert!(!is_pdf(&PathBuf::from("/tmp/a.png")));
    }

    #[test]
    fn pilihan_mesin_dari_konfigurasi() {
        let mock = engine_from_config("mock", None).expect("mock harus selalu tersedia");
        assert_eq!(mock.name(), "mock");

        let salah = engine_from_config("wat", None);
        assert!(matches!(salah, Err(OcrError::NotConfigured(_))));

        // Tanpa feature `tesseract`, permintaan tesseract harus memberi pesan yang jelas
        // (bukan panic, dan bukan error yang membingungkan).
        #[cfg(not(feature = "tesseract"))]
        {
            let res = engine_from_config("tesseract", Some("/usr/share/tessdata"));
            // `Box<dyn OcrEngine>` tidak `Debug` (objek trait tidak otomatis), jadi
            // `{other:?}` tidak bisa dipakai. Pesannya ditulis sendiri: nama galatnya saja
            // sudah cukup untuk mendiagnosis tanpa memaksa `Debug` pada seluruh engine.
            match res {
                Err(OcrError::NotConfigured(msg)) => assert!(msg.contains("tesseract")),
                Err(e) => panic!("harus NotConfigured, dapat galat lain: {e}"),
                Ok(engine) => panic!("harus NotConfigured, dapat mesin '{}'", engine.name()),
            }
        }
    }
}
