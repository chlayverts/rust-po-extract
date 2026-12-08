//! # okr — jalur OCR sungguhan untuk E1 dan E4
//!
//! Modul ini menjawab satu pertanyaan metodologis: **teks apa yang benar-benar dikirim ke
//! LLM?** Sebelumnya `eval` hanya membaca `source.txt` (rekaman) atau teks sintetis dari
//! ground truth. Dua jalur itu tidak menyentuh berkas asli, sehingga E1 (kualitas OCR) dan
//! E4 (OCR→teks vs multimodal) sebenarnya tidak pernah diukur.
//!
//! ## Jalur yang dibedakan
//!
//! | Mode | Yang dijalankan | Pertanyaan yang dijawab |
//! |---|---|---|
//! | `tesseract` | PDF digital → `pdftotext`; PDF pindaian → `pdftoppm` → Tesseract | seberapa baik sistem membaca berkas **asli** |
//! | `tesseract-pre` | sama, tetapi raster melewati [`po_ocr::preprocess`] | apakah preprocessing membantu (E1) |
//! | `synthetic` | teks dibangun dari ground truth | batas atas kualitas LLM saja |
//!
//! ## Mengapa CLI, bukan pustaka
//!
//! `po-ocr` punya mesin Tesseract di balik feature `tesseract` (leptess). Biner `eval`
//! sengaja **tidak** mengaktifkan feature itu: `cargo test` dan demo luring harus tetap
//! berjalan di mesin tanpa `libtesseract`. Memanggil biner `tesseract`/`pdftoppm`/
//! `pdftotext` membuat ketergantungan itu opsional saat runtime, dan pesan galatnya bisa
//! menyebut cara memasang.
//!
//! Rasterisasi memakai `po_ocr::pdf::rasterize` dan preprocessing memakai
//! `po_ocr::preprocess` supaya hanya ada **satu** implementasi di seluruh workspace — jalur
//! yang diuji E1 adalah jalur yang dipakai aplikasi.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use po_ocr::pdf;
use po_ocr::preprocess;

/// Pesan bantuan bila biner OCR tidak tersedia.
pub const OCR_HINT: &str = "Pasang Tesseract + Poppler lalu ulangi:\n  \
sudo apt install tesseract-ocr tesseract-ocr-ind poppler-utils\n\
Tanpa keduanya, jalankan --ocr auto atau --ocr synthetic (jalur LLM saja).";

/// Hasil pengambilan teks beserta asal-usulnya.
///
/// `asal` wajib dilaporkan: angka CER/F1 tanpa keterangan "teks dari lapisan PDF" atau
/// "teks dari OCR" tidak bisa dibandingkan dan mudah disalahartikan di BAB 5.
#[derive(Debug, Clone)]
pub struct OcrOutcome {
    pub text: String,
    /// `text-layer`, `tesseract`, atau `tesseract-pre`.
    pub asal: &'static str,
    /// Sudut deskew yang dipakai (derajat), bila preprocessing aktif.
    pub skew_deg: Option<f64>,
}

/// Ambil teks dari satu berkas (PDF atau gambar).
///
/// `preprocess` mengaktifkan jalur grayscale→kontras→deskew→Otsu (pembanding E1).
/// `scratch` adalah folder kerja untuk raster.
/// `async` karena jalur PDF memanggil perintah Poppler lewat `tokio::process`; tanpa ini
/// `.await` di dalamnya tidak sah dan crate tidak dapat dikompilasi.
pub async fn text_from_file(
    path: &Path,
    scratch: &Path,
    preprocess: bool,
) -> anyhow::Result<OcrOutcome> {
    if !path.exists() {
        anyhow::bail!("berkas sumber tidak ada: {}", path.display());
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match ext.as_str() {
        "pdf" => text_from_pdf(path, scratch, preprocess).await,
        "png" | "jpg" | "jpeg" => {
            let (img, skew) = maybe_preprocess(path, scratch, preprocess)?;
            Ok(OcrOutcome {
                text: ocr_image(&img)?,
                asal: if preprocess {
                    "tesseract-pre"
                } else {
                    "tesseract"
                },
                skew_deg: skew,
            })
        }
        other => anyhow::bail!("format '{other}' tidak didukung jalur OCR (pdf|png|jpg)"),
    }
}

/// Teks dari PDF: coba lapisan teks dulu, baru rasterisasi + OCR.
///
/// Urutan ini penting secara metodologi. Untuk PDF digital, `pdftotext` memberi teks yang
/// **lebih baik daripada OCR**; memaksakan OCR di situ akan membuat sistem terlihat buruk
/// karena alasan yang salah. Untuk PDF pindaian lapisan teks kosong dan rasterisasi
/// dijalankan. Jalur yang dipakai dikembalikan di [`OcrOutcome::asal`].
async fn text_from_pdf(
    path: &Path,
    scratch: &Path,
    preprocess: bool,
) -> anyhow::Result<OcrOutcome> {
    let dir = scratch.join("pdf");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("tidak dapat membuat folder kerja {}", dir.display()))?;

    // `inspect` memilih jalur yang sama dengan aplikasi (teks asli vs perlu OCR). Ia
    // memanggil `pdftotext` sekali untuk PDF digital — untuk E1 kita ingin teks itu apa
    // adanya, tanpa preprocessing (preprocessing hanya masuk akal pada citra).
    match pdf::inspect(path).await {
        Ok(pdf::PdfContent::TextLayer { text, .. }) => Ok(OcrOutcome {
            text,
            asal: "text-layer",
            skew_deg: None,
        }),
        // `PdfContent` tidak memiliki pola `Empty` (itu varian `PdfError`): menyatukan
        // keduanya dalam satu lengan `match` tidak sah karena tipenya berbeda.
        Ok(pdf::PdfContent::NeedsOcr { .. }) => {
            let pages = pdf::rasterize(path, &dir, 300)
                .await
                .map_err(|e| anyhow::anyhow!("rasterisasi PDF gagal: {e}\n{}", OCR_HINT))?;

            let mut teks = String::new();
            let mut last_skew: Option<f64> = None;
            for page in pages {
                let (img, skew) = maybe_preprocess(&page, &dir.join("pre"), preprocess)?;
                if skew.is_some() {
                    last_skew = skew;
                }
                teks.push_str(&ocr_image(&img)?);
                teks.push('\n');
            }
            Ok(OcrOutcome {
                text: teks,
                asal: if preprocess {
                    "tesseract-pre"
                } else {
                    "tesseract"
                },
                skew_deg: last_skew,
            })
        }
        Err(pdf::PdfError::Empty(_)) => Err(anyhow::anyhow!(
            "PDF tidak berisi teks maupun halaman gambar\n{}",
            OCR_HINT
        )),
        Err(e) => Err(anyhow::anyhow!("PDF tidak dapat dibaca: {e}\n{}", OCR_HINT)),
    }
}

/// OCR satu gambar dengan biner `tesseract`, memakai parameter yang sama dengan
/// `po-ocr::tesseract` (bahasa `ind+eng`, `psm 6`) agar hasil eval sebanding dengan sistem.
fn ocr_image(path: &Path) -> anyhow::Result<String> {
    let mut command = std::process::Command::new("tesseract");

    let out_base = path.with_extension("ocr");
    // `Path` & `PathBuf` sama-sama `AsRef<OsStr>`, jadi bisa diberikan langsung.
    // `arg` meminjam `&mut self`, karena itu `command` harus `mut`.
    let output = command
        .arg(path)
        .arg(&out_base)
        .args(["-l", "ind+eng", "--psm", "6"])
        .output()
        .map_err(|e| {
            anyhow::anyhow!(
                "biner `tesseract` tidak dapat dijalankan: {e}\n{}",
                OCR_HINT
            )
        })?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "tesseract gagal pada {} (status {}): {}",
            path.display(),
            output.status,
            err.trim()
        );
    }

    let txt = out_base.with_extension("txt");
    let text = std::fs::read_to_string(&txt)
        .with_context(|| format!("hasil OCR tidak ditemukan di {}", txt.display()))?;
    let _ = std::fs::remove_file(&txt);
    Ok(text)
}

/// Jalankan preprocessing `po_ocr` bila diminta; kembalikan berkas yang akan di-OCR.
///
/// Bila preprocessing gagal (mis. berkas JPEG — dekoder `po_ocr::preprocess` hanya menerima
/// PNG), OCR tetap dijalankan pada citra **mentah** dan kegagalannya ditulis ke stderr.
/// Percobaan E1 tidak boleh berhenti hanya karena satu dokumen berformat berbeda; tetapi
/// selisih hasilnya juga tidak boleh diam-diam dianggap sebagai "preprocessing tidak membantu".
fn maybe_preprocess(
    path: &Path,
    out_dir: &Path,
    aktif: bool,
) -> anyhow::Result<(PathBuf, Option<f64>)> {
    if !aktif {
        return Ok((path.to_path_buf(), None));
    }
    std::fs::create_dir_all(out_dir)?;
    let out = out_dir.join(format!(
        "{}_pre.png",
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("page")
    ));
    match preprocess::preprocess_png_file(path, &out) {
        Ok(skew) => Ok((out, Some(skew))),
        Err(e) => {
            eprintln!(
                "  ⚠ preprocessing {} dilewati ({e}); OCR memakai citra mentah",
                path.display()
            );
            Ok((path.to_path_buf(), None))
        }
    }
}

// ---------------------------------------------------------------------------
// CER / WER — metrik yang diminta `docs/06` untuk E1
// ---------------------------------------------------------------------------

/// Teks dibandingkan dalam bentuk ternormalisasi: huruf kecil, tanda baca dibuang,
/// spasi dirapatkan. Tanpa ini CER akan menghukum perbedaan yang tidak penting bagi
/// pembaca (titik dua setelah "No", spasi ganda) dan angkanya terlihat lebih buruk
/// daripada kenyataan.
pub fn normalize_for_cer(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Jarak edit pada tingkat **karakter** (Levenshtein, dua baris memori).
pub fn char_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    edit_distance(&a, &b)
}

/// Jarak edit pada tingkat **kata**.
pub fn word_distance(a: &str, b: &str) -> usize {
    let a: Vec<&str> = a.split_whitespace().collect();
    let b: Vec<&str> = b.split_whitespace().collect();
    edit_distance(&a, &b)
}

fn edit_distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Character Error Rate: `jarak / panjang acuan`, dibatasi 0–1 supaya satu dokumen yang
/// sangat rusak tidak mendominasi rata-rata.
pub fn cer(reference: &str, hyp: &str) -> f64 {
    let r = normalize_for_cer(reference);
    let h = normalize_for_cer(hyp);
    if r.is_empty() {
        return if h.is_empty() { 0.0 } else { 1.0 };
    }
    (char_distance(&r, &h) as f64 / r.chars().count() as f64).min(1.0)
}

/// Word Error Rate, dibatasi seperti CER.
pub fn wer(reference: &str, hyp: &str) -> f64 {
    let r = normalize_for_cer(reference);
    let h = normalize_for_cer(hyp);
    let n = r.split_whitespace().count();
    if n == 0 {
        return if h.trim().is_empty() { 0.0 } else { 1.0 };
    }
    (word_distance(&r, &h) as f64 / n as f64).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalisasi_membuang_tanda_baca_tanpa_menggabung_kata() {
        assert_eq!(
            normalize_for_cer("No. PO :  PO/2026/00001"),
            "no po po 2026 00001"
        );
        assert_eq!(normalize_for_cer("  "), "");
        assert_eq!(normalize_for_cer("Rp1.500.000,00"), "rp1 500 000 00");
    }

    #[test]
    fn cer_nol_untuk_teks_identik_setelah_normalisasi() {
        assert_eq!(cer("Total: Rp 1.500.000", "total rp 1 500 000"), 0.0);
        let c = cer("abcdefghij", "abcdefghix");
        assert!((c - 0.1).abs() < 1e-9, "dapat {c}");
    }

    #[test]
    fn cer_dibatasi_satu_untuk_keluaran_kacau() {
        let c = cer(
            "po",
            "teks yang sama sekali tidak berhubungan dan sangat panjang",
        );
        assert!(c <= 1.0, "CER harus ≤ 1, dapat {c}");
        assert_eq!(cer("", "ada isi"), 1.0);
        assert_eq!(cer("", ""), 0.0);
    }

    #[test]
    fn wer_menghitung_kata_bukan_karakter() {
        let w = wer("kertas a4 putih 80gsm", "kertas a4 putih 70gsm");
        assert!((w - 0.25).abs() < 1e-9, "dapat {w}");
        assert_eq!(wer("sama persis", "sama persis"), 0.0);
    }

    #[test]
    fn jarak_edit_kasus_kosong() {
        assert_eq!(char_distance("", ""), 0);
        assert_eq!(char_distance("abc", ""), 3);
        assert_eq!(char_distance("", "abc"), 3);
        assert_eq!(word_distance("a b", "a b c"), 1);
    }

    // `text_from_file` async: test memakai runtime kecil (fitur `rt` + `macros`).
    #[test]
    fn berkas_tidak_ada_ditolak_dengan_jalur() {
        let e = text_from_file(Path::new("/tidak/ada/source.pdf"), Path::new("/tmp"), false);
        // Pemanggilan async harus dijalankan di dalam runtime; tanpa ini test tidak sah.
        assert!(block_on(e).is_err());
    }

    #[test]
    fn format_tak_dikenal_ditolak() {
        // `source.docx` tidak ada, jadi yang diuji adalah jalur "berkas tidak ada".
        assert!(block_on(text_from_file(
            Path::new("source.docx"),
            Path::new("/tmp"),
            false
        ))
        .is_err());
    }

    #[test]
    fn berkas_ada_tapi_format_aneh_ditolak_dengan_pesan_format() {
        let dir = std::env::temp_dir().join("eval-okr-format");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("source.docx");
        std::fs::write(&path, b"bukan pdf").unwrap();
        let err = block_on(text_from_file(&path, &dir, false))
            .unwrap_err()
            .to_string();
        let _ = std::fs::remove_file(&path);
        assert!(err.contains("tidak didukung"), "pesan: {err}");
    }

    /// Jalankan future sampai selesai pada runtime kecil (tanpa menambah `#[tokio::main]`).
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime uji")
            .block_on(f)
    }
}
