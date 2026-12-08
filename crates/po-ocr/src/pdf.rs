//! Penanganan PDF tanpa dependensi Rust berat.
//!
//! Alasan desain: `pdfium`/`mupdf` sulit dibangun lintas platform, sedangkan Poppler
//! (`pdftotext`, `pdftoppm`) hampir selalu tersedia di Linux/macOS dan mudah dipasang di
//! Windows (WSL2). Pendekatan ini juga memberi dua jalur yang **penting untuk akurasi**:
//!
//! - **PDF digital** ("text layer" ada) → dibaca langsung, tanpa OCR. Hasilnya sempurna,
//!   sehingga kesalahan yang tersisa murni dari LLM. Ini pembeda penting di BAB 5.
//! - **PDF hasil scan** (text layer kosong) → halaman dirasterisasi lalu di-OCR.
//!
//! Bila Poppler tidak terpasang, modul ini mengembalikan [`PdfError::ToolMissing`] dengan
//! petunjuk pemasangan — bukan panic, dan bukan teks karangan.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("berkas PDF tidak ditemukan: {0}")]
    NotFound(String),

    #[error("alat '{tool}' tidak tersedia. {hint}")]
    ToolMissing { tool: String, hint: String },

    // `#[error(...)]` hanya bisa menampilkan nilai ber-`Display`; `Option<i32>` tidak punya
    // `Display`. Bentuk `code.map(..).as_deref().unwrap_or("?")` di atribut ini juga tidak
    // sah, jadi kode keluar dibungkus sebagai teks saat error dibuat.
    #[error("alat '{tool}' gagal (kode {code}): {message}")]
    ToolFailed {
        tool: String,
        code: String,
        message: String,
    },

    #[error("PDF tidak berisi teks maupun halaman gambar: {0}")]
    Empty(String),

    #[error("kesalahan I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Hasil pembacaan PDF.
#[derive(Debug, Clone)]
pub enum PdfContent {
    /// PDF digital: teks sudah ada, **tidak perlu OCR**.
    TextLayer { text: String, pages: u32 },
    /// PDF hasil scan: perlu dirasterisasi lalu di-OCR.
    NeedsOcr { pages: u32 },
}

/// Petunjuk pemasangan Poppler (dipakai pada pesan error).
pub const POPPLER_HINT: &str = "Pasang Poppler: Ubuntu/Debian `sudo apt install poppler-utils`, \
                                macOS `brew install poppler`, Windows gunakan WSL2. \
                                Alternatif tanpa Poppler: konversi PDF ke PNG lebih dulu, \
                                atau jalankan dengan OCR_ENGINE=mock.";

/// Ambang minimal karakter agar text layer dianggap nyata.
///
/// PDF hasil scan sering tetap memiliki text layer tipis (mis. satu baris "Scanned by
/// CamScanner"). Ambang 40 karakter sejalan dengan [`crate::MIN_USABLE_CHARS`].
pub const MIN_TEXT_LAYER_CHARS: usize = 40;

/// Baca PDF dan tentukan apakah perlu OCR.
pub async fn inspect(path: &Path) -> Result<PdfContent, PdfError> {
    if !path.exists() {
        return Err(PdfError::NotFound(path.display().to_string()));
    }

    let text = extract_text(path, None).await?;
    let pages = count_pages(path).await.unwrap_or(1);

    if text.trim().chars().count() >= MIN_TEXT_LAYER_CHARS {
        Ok(PdfContent::TextLayer { text, pages })
    } else {
        Ok(PdfContent::NeedsOcr { pages })
    }
}

/// Ekstrak teks dengan `pdftotext -layout` (mempertahankan tata letak tabel).
///
/// `-layout` penting: tanpa itu, kolom tabel PO akan dibaca berurutan per baris teks,
/// sehingga harga dan jumlah bisa tertukar sebelum sampai ke LLM.
///
/// Pada PDF hasil scan, `pdftotext` mengembalikan string kosong (bukan error), dan itu
/// memang yang kita inginkan: pemanggil lalu memilih jalur OCR.
pub async fn extract_text(path: &Path, page: Option<u32>) -> Result<String, PdfError> {
    let mut cmd = Command::new("pdftotext");
    cmd.arg("-layout").arg("-enc").arg("UTF-8");
    if let Some(p) = page {
        cmd.arg("-f")
            .arg(p.to_string())
            .arg("-l")
            .arg(p.to_string());
    }
    cmd.arg(path).arg("-"); // "-" = tulis ke stdout
    cmd.stdin(Stdio::null()).stderr(Stdio::piped());

    let output = run(cmd, "pdftotext").await?;
    Ok(output)
}

/// Jumlah halaman PDF (dari `pdfinfo`). Gagal → `None`; jumlah halaman bukan hal kritis.
pub async fn count_pages(path: &Path) -> Option<u32> {
    let mut cmd = Command::new("pdfinfo");
    cmd.arg(path).stdin(Stdio::null()).stderr(Stdio::null());
    let out = cmd.output().await.ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Pages:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

/// Rasterisasi PDF menjadi PNG per halaman (`pdftoppm -r <dpi> -png`).
///
/// Mengembalikan daftar berkas gambar yang dibuat, terurut. 300 dpi dipakai karena
/// pengujian awal menunjukkan angka kecil (mis. `1`, `l`) mulai terbaca benar pada
/// resolusi itu; 150 dpi masih sering salah pada tabel berukuran kecil.
pub async fn rasterize(path: &Path, out_dir: &Path, dpi: u32) -> Result<Vec<PathBuf>, PdfError> {
    std::fs::create_dir_all(out_dir)?;
    let prefix = out_dir.join("page");

    let mut cmd = Command::new("pdftoppm");
    cmd.arg("-r")
        .arg(dpi.to_string())
        .arg("-png")
        .arg(path)
        .arg(&prefix)
        .stdin(Stdio::null())
        .stderr(Stdio::piped());

    let _ = run(cmd, "pdftoppm").await?;

    let mut files: Vec<PathBuf> = std::fs::read_dir(out_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("png"))
        .collect();
    files.sort();

    if files.is_empty() {
        return Err(PdfError::Empty(path.display().to_string()));
    }
    Ok(files)
}

/// Jalankan perintah dan kembalikan stdout sebagai teks.
///
/// Membedakan dua kegagalan yang sering tertukar:
/// - program tidak ada (`NotFound`) → pesan "pasang dulu" + petunjuk;
/// - program ada tapi gagal → sertakan stderr agar operator bisa mendiagnosis.
async fn run(mut cmd: Command, tool: &str) -> Result<String, PdfError> {
    let output = match cmd.output().await {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(PdfError::ToolMissing {
                tool: tool.to_string(),
                hint: POPPLER_HINT.to_string(),
            })
        }
        Err(e) => return Err(PdfError::Io(e)),
    };

    if !output.status.success() {
        return Err(PdfError::ToolFailed {
            tool: tool.to_string(),
            code: output
                .status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "sinyal".to_string()),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Apakah Poppler tersedia di mesin ini? Dipakai `po-app doctor` dan untuk memilih
/// strategi pemrosesan sebelum menjalankan pipeline panjang.
pub async fn poppler_available() -> bool {
    let mut cmd = Command::new("pdftotext");
    cmd.arg("-v").stdin(Stdio::null()).stderr(Stdio::null());
    cmd.output().await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn berkas_tidak_ada_ditolak() {
        let err = inspect(Path::new("/tmp/tidak-ada-9999.pdf"))
            .await
            .unwrap_err();
        assert!(matches!(err, PdfError::NotFound(_)));
    }

    #[tokio::test]
    async fn berkas_bukan_pdf_menghasilkan_error_tool_atau_io() {
        // Berkas ada tapi bukan PDF yang valid: entah `pdftotext` tidak terpasang
        // (ToolMissing) atau tersedia dan menolak berkas (ToolFailed).
        let dir = std::env::temp_dir().join("po-ocr-pdf-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("bukan.pdf");
        std::fs::write(&p, b"ini bukan pdf").unwrap();

        match inspect(&p).await {
            Err(PdfError::ToolMissing { .. }) | Err(PdfError::ToolFailed { .. }) => {}
            Ok(_) => panic!("harusnya gagal"),
            Err(e) => panic!("error tak terduga: {e}"),
        }
    }

    // Ambang text-layer tidak boleh lebih kecil dari ambang "teks layak" pipeline, agar PDF
    // yang text layer-nya sangat tipis tetap dirasterisasi (bukan dianggap selesai lalu gagal
    // di tahap validasi). Ditegakkan sebagai **const assertion**: kedua nilai adalah konstanta,
    // sehingga `assert!` di dalam uji hanya memeriksa hal yang sudah pasti pada waktu kompilasi.
    const _: () = assert!(MIN_TEXT_LAYER_CHARS >= crate::MIN_USABLE_CHARS);
}
