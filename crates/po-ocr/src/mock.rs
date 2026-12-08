//! Mesin OCR mock — deterministik, tanpa Tesseract.
//!
//! Tiga fungsi:
//!
//! 1. **Pengujian pipeline** tanpa dependensi native: hasil selalu sama untuk berkas
//!    yang sama, sehingga kebenaran status/validasi bisa diuji.
//! 2. **Demo luring** saat sidang (internet/Tesseract bermasalah).
//! 3. **Pembanding eksperimen**: memisahkan kesalahan LLM dari kesalahan OCR.
//!
//! Sumber teks yang dicoba, berurutan:
//! 1. berkas pendamping `source.txt` di folder yang sama (dipakai dataset),
//! 2. variabel `MOCK_OCR_TEXT`,
//! 3. teks pengganti generik yang menandai bahwa OCR belum nyata.

use async_trait::async_trait;
use std::path::Path;

use crate::{OcrEngine, OcrError, OcrResult, Word};

/// Teks pengganti bila tidak ada sumber teks apa pun.
pub const FALLBACK_TEXT: &str = "\
PURCHASE ORDER
No. PO : PO/2026/00000
Tanggal : 1 Januari 2026
Kepada : PT Contoh Vendor
NPWP: 00.000.000.0-000.000
No Deskripsi Qty Satuan Harga Satuan Jumlah
1 Barang Contoh 10 pcs 10.000 100.000
Subtotal 100.000
PPN 11% 11.000
TOTAL Rp 111.000
[DOKUMEN CONTOH - mesin OCR mock, bukan hasil Tesseract]";

pub struct MockOcrEngine {
    /// Keyakinan yang dilaporkan (mensimulasikan kualitas OCR).
    confidence: f32,
    /// Bila diisi, selalu memakai teks ini (mengabaikan berkas pendamping).
    override_text: Option<String>,
}

impl MockOcrEngine {
    pub fn new(confidence: f32) -> Self {
        MockOcrEngine {
            confidence: confidence.clamp(0.0, 1.0),
            override_text: None,
        }
    }

    /// Konfigurasi dari environment: `MOCK_OCR_CONFIDENCE` (default 0.9),
    /// `MOCK_OCR_TEXT` (opsional).
    pub fn from_env() -> Self {
        let confidence = std::env::var("MOCK_OCR_CONFIDENCE")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.9);
        let override_text = std::env::var("MOCK_OCR_TEXT")
            .ok()
            .filter(|t| !t.is_empty());
        MockOcrEngine {
            confidence: confidence.clamp(0.0, 1.0),
            override_text,
        }
    }

    /// Selalu mengembalikan teks tertentu — dipakai unit test.
    pub fn with_text(text: impl Into<String>) -> Self {
        MockOcrEngine {
            confidence: 0.95,
            override_text: Some(text.into()),
        }
    }

    /// Cari berkas pendamping teks (`<nama>.txt` di folder yang sama).
    fn sidecar_text(image_path: &Path) -> Option<String> {
        let dir = image_path.parent()?;
        let stem = image_path.file_stem()?.to_str()?;
        let candidate = dir.join(format!("{stem}.txt"));
        std::fs::read_to_string(candidate).ok()
    }
}

#[async_trait]
impl OcrEngine for MockOcrEngine {
    fn name(&self) -> &str {
        "mock"
    }

    async fn recognize(&self, image_path: &Path) -> Result<OcrResult, OcrError> {
        if !image_path.exists() {
            return Err(OcrError::NotFound(image_path.display().to_string()));
        }

        let text = self
            .override_text
            .clone()
            .or_else(|| Self::sidecar_text(image_path))
            .unwrap_or_else(|| FALLBACK_TEXT.to_string());

        // Kata-kata dipotong dari teks agar antarmuka bisa menampilkan highlight
        // dan struktur `OcrResult` tetap sama dengan mesin sungguhan.
        let words: Vec<Word> = text
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| Word {
                text: w.to_string(),
                conf: self.confidence,
                // bbox sintetis: satu baris per 20 kata, tinggi 20px
                bbox: (
                    ((i % 20) * 40) as f32,
                    ((i / 20) * 20) as f32,
                    ((i % 20) * 40 + 38) as f32,
                    ((i / 20) * 20 + 18) as f32,
                ),
            })
            .collect();

        Ok(OcrResult {
            text,
            mean_confidence: Some(self.confidence),
            words,
            page_count: 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("po-ocr-test-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn berkas_tidak_ada_menghasilkan_error_jelas() {
        let engine = MockOcrEngine::new(0.9);
        let err = engine
            .recognize(Path::new("/tmp/tidak-ada-pasti-9999.png"))
            .await
            .unwrap_err();
        assert!(matches!(err, OcrError::NotFound(_)));
    }

    #[tokio::test]
    async fn memakai_berkas_pendamping_txt() {
        let dir = temp_dir("sidecar");
        let img = dir.join("source.png");
        std::fs::write(&img, b"bukan gambar sungguhan").unwrap();
        let mut f = std::fs::File::create(dir.join("source.txt")).unwrap();
        // Teks pendamping harus melewati ambang `MIN_USABLE_CHARS` (40); satu baris pendek
        // membuat `is_usable()` bernilai false dan test gagal karena panjang, bukan logika.
        writeln!(
            f,
            "PURCHASE ORDER No. PO : PO/2026/00777\nSupplier: PT Sinar Abadi Teknik\n\
             Total: Rp 1.110.000"
        )
        .unwrap();

        let engine = MockOcrEngine::new(0.9);
        let res = engine.recognize(&img).await.unwrap();
        assert!(res.text.contains("PO/2026/00777"));
        assert_eq!(res.page_count, 1);
        assert!(res.is_usable());
        assert!(res.words.len() >= 5);
        assert!((res.mean_confidence.unwrap() - 0.9).abs() < 1e-6);
    }

    #[tokio::test]
    async fn tanpa_pendamping_memakai_teks_pengganti() {
        let dir = temp_dir("fallback");
        let img = dir.join("foto.jpg");
        std::fs::write(&img, b"x").unwrap();

        let engine = MockOcrEngine::new(0.5);
        let res = engine.recognize(&img).await.unwrap();
        assert!(res.text.contains("DOKUMEN CONTOH"));
        assert!(res.text.contains("PURCHASE ORDER"));
        assert!((res.mean_confidence.unwrap() - 0.5).abs() < 1e-6);
    }

    #[tokio::test]
    async fn hasil_deterministik_untuk_berkas_sama() {
        let engine = MockOcrEngine::with_text("PURCHASE ORDER PO/2026/00001");
        let dir = temp_dir("deterministic");
        let img = dir.join("a.png");
        std::fs::write(&img, b"x").unwrap();

        let a = engine.recognize(&img).await.unwrap();
        let b = engine.recognize(&img).await.unwrap();
        assert_eq!(a, b);
    }

    #[tokio::test]
    async fn keyakinan_di_luar_rentang_di_clamp() {
        let engine = MockOcrEngine::new(5.0);
        let dir = temp_dir("clamp");
        let img = dir.join("b.png");
        std::fs::write(&img, b"x").unwrap();
        let res = engine.recognize(&img).await.unwrap();
        assert_eq!(res.mean_confidence, Some(1.0));
    }

    #[test]
    fn nama_mesin_stabil() {
        assert_eq!(MockOcrEngine::new(0.9).name(), "mock");
    }
}
