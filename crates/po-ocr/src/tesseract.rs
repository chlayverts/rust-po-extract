//! Mesin OCR Tesseract (di balik feature `tesseract`).
//!
//! ## Mengapa `spawn_blocking`
//!
//! `leptess` membungkus pustaka C yang **sinkron dan CPU-bound**. Memanggilnya langsung
//! di dalam `async fn` akan memblokir thread runtime Tokio — pada satu worker, seluruh
//! server berhenti melayani permintaan lain selama OCR berjalan (bisa detik-an per
//! halaman). Karena itu pemanggilan dilakukan di [`tokio::task::spawn_blocking`], yang
//! memindahkannya ke thread pool blocking.
//!
//! ## Parameter yang dipakai dan alasannya (dibutuhkan di BAB 4)
//!
//! | Parameter | Nilai | Alasan |
//! |---|---|---|
//! | bahasa | `ind+eng` | PO Indonesia memakai istilah Inggris ("PO", "Subtotal") |
//! | `psm` | 6 (uniform block) | tata letak PO satu kolom dengan tabel; mode 3 (auto) sering memecah tabel |
//! | `oem` | 1 (LSTM) | akurasi terbaik untuk teks modern |
//!
//! Nilai ini dapat diubah lewat environment (`TESSERACT_PSM`, `TESSERACT_LANG`) agar
//! eksperimen E1 (`docs/06` §2) bisa dijalankan tanpa mengubah kode.

use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::{OcrEngine, OcrError, OcrResult, Word};

pub struct TesseractEngine {
    tessdata: Option<PathBuf>,
    lang: String,
    psm: i32,
}

impl TesseractEngine {
    /// Buat engine. `tessdata` adalah folder berisi `ind.traineddata`.
    ///
    /// Bila `None`, pustaka memakai `TESSDATA_PREFIX` dari environment sistem.
    pub fn new(tessdata: Option<&str>) -> Result<Self, OcrError> {
        let lang = std::env::var("TESSERACT_LANG").unwrap_or_else(|_| "ind+eng".to_string());
        let psm = std::env::var("TESSERACT_PSM")
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(6);

        let tessdata = tessdata.map(PathBuf::from);

        if let Some(dir) = &tessdata {
            let has_ind = dir.join("ind.traineddata").exists();
            let has_eng = dir.join("eng.traineddata").exists();
            if !has_ind && !has_eng {
                return Err(OcrError::NotConfigured(format!(
                    "TESSDATA_PREFIX={} tidak berisi ind.traineddata/eng.traineddata. \
                     Unduh dari https://github.com/tesseract-ocr/tessdata",
                    dir.display()
                )));
            }
            if !has_ind {
                tracing::warn!(
                    path = %dir.display(),
                    "ind.traineddata tidak ditemukan; hasil untuk teks Indonesia akan menurun"
                );
            }
        }

        Ok(TesseractEngine {
            tessdata,
            lang,
            psm,
        })
    }

    /// Nama versi untuk `extraction_jobs.ocr_engine` (jejak audit).
    pub fn version_tag(&self) -> String {
        format!("tesseract-p{}-{}", self.psm, self.lang)
    }
}

#[async_trait]
impl OcrEngine for TesseractEngine {
    fn name(&self) -> &str {
        "tesseract"
    }

    async fn recognize(&self, image_path: &Path) -> Result<OcrResult, OcrError> {
        if !image_path.exists() {
            return Err(OcrError::NotFound(image_path.display().to_string()));
        }

        let path = image_path.to_path_buf();
        let tessdata = self.tessdata.clone();
        let lang = self.lang.clone();
        let psm = self.psm;

        // Pindahkan kerja CPU-bound ke thread blocking (lihat dokumentasi modul).
        let joined = tokio::task::spawn_blocking(move || -> Result<OcrResult, OcrError> {
            let datapath = tessdata
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            let mut api = leptess::LepTess::new(
                if datapath.is_empty() {
                    None
                } else {
                    Some(datapath.as_str())
                },
                &lang,
            )
            .map_err(|e| OcrError::NotConfigured(format!("gagal inisialisasi Tesseract: {e}")))?;

            if let Err(e) = api.set_variable(leptess::Variable::TesseditPagesegMode, &psm.to_string()) {
                tracing::warn!(error = %e, "gagal menyetel psm; memakai nilai bawaan");
            }

            api.set_image(&path)
                .map_err(|e| OcrError::ToolFailed {
                    tool: "tesseract".into(),
                    message: format!("gagal memuat gambar: {e}"),
                })?;

            let text = api.get_utf8_text().map_err(|e| OcrError::ToolFailed {
                tool: "tesseract".into(),
                message: format!("gagal membaca teks: {e}"),
            })?;

            // hOCR berisi kotak pembatas + keyakinan per kata (`x_wconf`).
            let words = match api.get_hocr_text(0) {
                Ok(hocr) => parse_hocr_words(&hocr),
                Err(e) => {
                    tracing::warn!(error = %e, "hOCR tidak tersedia; bbox tidak dapat diisi");
                    Vec::new()
                }
            };

            let mean = if words.is_empty() {
                None
            } else {
                Some(words.iter().map(|w| w.conf).sum::<f32>() / words.len() as f32)
            };

            Ok(OcrResult {
                text,
                mean_confidence: mean,
                words,
                page_count: 1,
            })
        })
        .await
        .map_err(|e| OcrError::ToolFailed {
            tool: "tesseract".into(),
            message: format!("task OCR gagal: {e}"),
        })?;

        joined
    }
}

/// Parse kata dari hOCR: `<span class='ocrx_word' ... title='bbox x0 y0 x1 y1; x_wconf 93'>kata</span>`.
///
/// Parser dibuat manual (tanpa `scraper`) karena format hOCR yang dihasilkan Tesseract
/// sangat teratur, dan mengurangi dependensi berarti mempercepat build di laptop.
pub fn parse_hocr_words(hocr: &str) -> Vec<Word> {
    let mut out = Vec::new();

    for chunk in hocr.split("ocrx_word").skip(1) {
        // title='bbox 10 20 100 40; x_wconf 93'
        let title = match chunk.find("title='").or_else(|| chunk.find("title=\"")) {
            Some(idx) => {
                let rest = &chunk[idx + 7..];
                match rest.find('\'') {
                    Some(end) => &rest[..end],
                    None => continue,
                }
            }
            None => continue,
        };

        let mut bbox = None;
        let mut conf = None;
        for part in title.split(';') {
            let part = part.trim();
            if let Some(rest) = part.strip_prefix("bbox") {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|v| v.parse::<f32>().ok())
                    .collect();
                if nums.len() == 4 {
                    bbox = Some((nums[0], nums[1], nums[2], nums[3]));
                }
            } else if let Some(rest) = part.strip_prefix("x_wconf") {
                if let Ok(v) = rest.trim().parse::<f32>() {
                    conf = Some((v / 100.0).clamp(0.0, 1.0));
                }
            }
        }

        // Teks kata ada setelah '>' pertama
        let text = match chunk.find('>') {
            Some(i) => {
                let rest = &chunk[i + 1..];
                let end = rest.find('<').unwrap_or(rest.len());
                html_unescape(rest[..end].trim())
            }
            None => continue,
        };

        if text.is_empty() {
            continue;
        }

        out.push(Word {
            text,
            conf: conf.unwrap_or(0.0),
            bbox: bbox.unwrap_or((0.0, 0.0, 0.0, 0.0)),
        });
    }

    out
}

/// Unescape entitas HTML umum pada hOCR (`&amp;`, `&lt;`, `&#39;`, ...).
fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<div class='ocr_page'>
      <span class='ocr_line'>
        <span class='ocrx_word' id='word_1_1' title='bbox 100 200 220 230; x_wconf 96'>PURCHASE</span>
        <span class='ocrx_word' id='word_1_2' title='bbox 230 200 300 230; x_wconf 91'>ORDER</span>
        <span class='ocrx_word' id='word_1_3' title='bbox 310 200 420 230; x_wconf 55'>PO/2026/00123</span>
      </span>
    </div>"#;

    #[test]
    fn parse_hocr_mengambil_teks_bbox_dan_keyakinan() {
        let words = parse_hocr_words(SAMPLE);
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].text, "PURCHASE");
        assert_eq!(words[0].bbox, (100.0, 200.0, 220.0, 230.0));
        assert!((words[0].conf - 0.96).abs() < 1e-6);
        assert!((words[2].conf - 0.55).abs() < 1e-6);
    }

    #[test]
    fn parse_hocr_mengabaikan_span_ocr_line() {
        // `ocr_line` juga mengandung kata "word" di nama kelas? Tidak — tapi parser harus
        // tetap hanya mengambil `ocrx_word`.
        let html = "<span class='ocr_line' title='bbox 0 0 10 10'>baris</span>";
        assert!(parse_hocr_words(html).is_empty());
    }

    #[test]
    fn parse_hocr_tahan_terhadap_input_rusak() {
        assert!(parse_hocr_words("").is_empty());
        assert!(parse_hocr_words("<span class='ocrx_word'>tanpa title</span>").is_empty());
        // bbox tidak lengkap → tetap masuk dengan bbox nol
        let w = parse_hocr_words(
            "<span class='ocrx_word' title='bbox 1 2; x_wconf 80'>kata</span>",
        );
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].bbox, (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn unescape_entitas_html() {
        assert_eq!(html_unescape("A &amp; B"), "A & B");
        assert_eq!(html_unescape("&lt;PO&gt;"), "<PO>");
        assert_eq!(html_unescape("it&#39;s"), "it's");
    }

    #[test]
    fn kata_di_tepi_dokumen() {
        let html = r#"<span class='ocrx_word' title='bbox 0 0 5 5; x_wconf 100'>x</span>"#;
        let w = parse_hocr_words(html);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].text, "x");
        assert_eq!(w[0].conf, 1.0);
    }
}
