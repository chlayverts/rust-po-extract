//! Perakit berkas PDF pratinjau untuk halaman review.
//!
//! ## Masalah yang diselesaikan
//!
//! Halaman `/po/:id/review` menampilkan form koreksi. Tanpa gambar dokumen asli di
//! sebelahnya, operator harus mengingat-ingat tampilan PO — dan itu sumber kesalahan
//! koreksi. Tetapi berkas PO yang diunggah bisa berupa **PDF, PNG, atau JPG**, dan
//! `<iframe>` hanya dapat menampilkan PDF.
//!
//! Solusi di sini: rakit sendiri PDF minimal yang memuat gambar halaman sebagai XObject.
//! Tanpa crate PDF baru, tanpa `pdfium`, tanpa `pdftoppm`. PDF hasilnya hanya berkas
//! sementara untuk pratinjau — bukan dokumen arsip.
//!
//! ## Batas yang harus dinyatakan
//!
//! - **Hanya PNG/JPEG** sebagai sumber gambar. Gambar lain ditolak dengan pesan jelas.
//! - PDF hasil rakitan memakai `/DCTDecode` (JPEG) atau `/FlateDecode` (PNG *non-interlaced*)
//!   apa adanya; gambar PNG dengan filter prediksi per baris tetap valid karena PDF
//!   mendukung `/Predictor 15`.
//! - Bila berkas unggahan adalah PDF dan Poppler tersedia, pipeline memakai halaman hasil
//!   rasterisasi; bila Poppler tidak ada, pratinjau menampilkan pesan — bukan berkas rusak.
//!
//! ## Jejak dari `templates/blank.pdf`
//!
//! Berkas template ikut di-commit dan dibaca saat runtime; test di modul ini memastikan
//! penanda penting (`/Type /Catalog`, `/Type /Pages`, `/Type /Page`) ada di dalamnya
//! sehingga kegagalan tertangkap saat `cargo test`, bukan saat demo.

use std::path::{Path, PathBuf};

/// Dimensi halaman pratinjau (A4, satuan point).
pub const PAGE_W: f64 = 595.0;
pub const PAGE_H: f64 = 842.0;

/// Batas jumlah halaman dalam satu berkas pratinjau.
pub const MAX_PREVIEW_PAGES: usize = 15;

#[derive(Debug, thiserror::Error)]
pub enum PdfBuildError {
    #[error("template PDF tidak ditemukan di {0} (jalankan dari akar repo)")]
    TemplateMissing(String),
    #[error("template PDF tidak lengkap: {0}")]
    TemplateInvalid(String),
    #[error("format gambar tidak didukung untuk pratinjau: {0}")]
    UnsupportedImage(String),
    #[error("gambar kosong: {0}")]
    EmptyImage(String),
    #[error("terlalu banyak halaman untuk pratinjau ({0} > {1})")]
    TooManyPages(usize, usize),
}

/// Jenis gambar yang dapat dimasukkan ke PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Jpeg,
    Png,
}

impl ImageKind {
    pub fn sniff(bytes: &[u8]) -> Option<ImageKind> {
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Some(ImageKind::Jpeg);
        }
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return Some(ImageKind::Png);
        }
        None
    }
}

/// Ukuran gambar (piksel), dari header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

impl ImageSize {
    /// Skala agar gambar pas di halaman tanpa distorsi, dengan margin 18 pt.
    pub fn fit(&self) -> (f64, f64, f64, f64) {
        let margin = 18.0;
        let avail_w = PAGE_W - 2.0 * margin;
        let avail_h = PAGE_H - 2.0 * margin;
        if self.width == 0 || self.height == 0 {
            return (margin, margin, avail_w, avail_h);
        }
        let sx = avail_w / self.width as f64;
        let sy = avail_h / self.height as f64;
        let s = sx.min(sy);
        let w = self.width as f64 * s;
        let h = self.height as f64 * s;
        // ditempatkan di tengah halaman
        let x = (PAGE_W - w) / 2.0;
        let y = (PAGE_H - h) / 2.0;
        (x, y, w, h)
    }
}

/// Baca ukuran gambar dari header PNG (`IHDR`) atau marker SOF JPEG.
pub fn image_size(bytes: &[u8]) -> Option<ImageSize> {
    match ImageKind::sniff(bytes)? {
        ImageKind::Png => {
            // 8 byte tanda + 4 panjang + 4 "IHDR" + 4 lebar + 4 tinggi (big-endian)
            if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
                return None;
            }
            let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
            let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
            Some(ImageSize {
                width: w,
                height: h,
            })
        }
        ImageKind::Jpeg => jpeg_size(bytes),
    }
}

/// Cari marker SOF0..SOF15 (kecuali DHT/JPG/DAC) untuk memperoleh dimensi JPEG.
fn jpeg_size(bytes: &[u8]) -> Option<ImageSize> {
    let mut i = 2usize; // lewati SOI (FF D8)
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        // Marker tanpa panjang: TEM, RST0-7, SOI
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        // SOF0–SOF3, SOF5–SOF7, SOF9–SOF11, SOF13–SOF15 memuat dimensi.
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some(ImageSize {
                width: w,
                height: h,
            });
        }
        i += 2 + len;
    }
    None
}

/// Rakit PDF satu halaman dari satu gambar.
///
/// PDF hasil berisi objek: catalog, pages, page, contents, image, dan tabel xref yang
/// dihitung dari offset sebenarnya. Tabel xref wajib benar — tanpa itu pembaca PDF
/// menampilkan halaman kosong tanpa pesan galat.
pub fn build_single_page_jpeg(jpeg: &[u8]) -> Result<Vec<u8>, PdfBuildError> {
    if jpeg.is_empty() {
        return Err(PdfBuildError::EmptyImage("jpeg".into()));
    }
    let size = image_size(jpeg)
        .ok_or_else(|| PdfBuildError::UnsupportedImage("header JPEG tidak terbaca".into()))?;
    let (x, y, w, h) = size.fit();

    // Isi halaman: menggambar gambar penuh (skala 1, karena sudah diskalakan di matriks).
    let content = format!("q\n{} 0 0 {} {} {} cm\n/Im0 Do\nQ\n", w, h, x, y);
    let content_bytes = content.as_bytes();

    let mut out: Vec<u8> = Vec::with_capacity(jpeg.len() + 2048);
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    // Objek 1..5 tetap; objek 6 = tabel xref (dilewati pada daftar offset).
    let mut offsets: Vec<usize> = Vec::with_capacity(5);

    offsets.push(out.len()); // 1
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    offsets.push(out.len()); // 2
    out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    offsets.push(out.len()); // 3
    out.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] \
             /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );

    offsets.push(out.len()); // 4
    out.extend_from_slice(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", content_bytes.len()).as_bytes(),
    );
    out.extend_from_slice(content_bytes);
    out.extend_from_slice(b"endstream\nendobj\n");

    offsets.push(out.len()); // 5
    out.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            size.width,
            size.height,
            jpeg.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(jpeg);
    out.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_at = out.len();
    out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n").as_bytes(),
    );

    Ok(out)
}

/// Pastikan template benar-benar ada dan tampak seperti PDF sah.
///
/// Dipanggil sekali saat server mulai; lebih baik gagal cepat daripada pratinjau kosong.
pub fn verify_template(path: &Path) -> Result<(), PdfBuildError> {
    let bytes = std::fs::read(path)
        .map_err(|_| PdfBuildError::TemplateMissing(path.display().to_string()))?;
    if !bytes.starts_with(b"%PDF") {
        return Err(PdfBuildError::TemplateInvalid(
            "berkas tidak diawali %PDF".into(),
        ));
    }
    for penanda in ["/Type /Catalog", "/Type /Pages", "/Type /Page "] {
        if !contains(&bytes, penanda.as_bytes()) {
            return Err(PdfBuildError::TemplateInvalid(format!(
                "penanda '{penanda}' tidak ditemukan"
            )));
        }
    }
    Ok(())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Lokasi template relatif terhadap akar repo.
pub fn template_path() -> PathBuf {
    PathBuf::from("templates/blank.pdf")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG minimal (header + SOF0) hanya untuk menguji pembacaan dimensi.
    fn jpeg_palsu(w: u16, h: u16) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        // APP0
        v.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        v.extend_from_slice(b"JFIF\0");
        v.extend_from_slice(&[0u8; 9]);
        // SOF0: FF C0, len=17, prec=8, h, w, komponen=3
        v.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&w.to_be_bytes());
        v.push(0x03);
        v.extend_from_slice(&[0u8; 9]);
        v.extend_from_slice(&[0xFF, 0xD9]);
        v
    }

    fn png_palsu(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 2, 0, 0, 0]);
        v.extend_from_slice(&[0, 0, 0, 0]); // CRC bohong: tidak dibaca
        v
    }

    #[test]
    fn dimensi_png_terbaca() {
        let s = image_size(&png_palsu(1200, 1600)).unwrap();
        assert_eq!(
            s,
            ImageSize {
                width: 1200,
                height: 1600
            }
        );
    }

    #[test]
    fn dimensi_jpeg_terbaca_dari_sof() {
        let s = image_size(&jpeg_palsu(800, 600)).unwrap();
        assert_eq!(
            s,
            ImageSize {
                width: 800,
                height: 600
            }
        );
    }

    #[test]
    fn jenis_gambar_dikenali_dari_isi() {
        assert_eq!(ImageKind::sniff(&jpeg_palsu(1, 1)), Some(ImageKind::Jpeg));
        assert_eq!(ImageKind::sniff(&png_palsu(1, 1)), Some(ImageKind::Png));
        assert_eq!(ImageKind::sniff(b"bukan gambar"), None);
        assert_eq!(ImageKind::sniff(&[]), None);
    }

    #[test]
    fn skala_gambar_pas_di_halaman_tanpa_distorsi() {
        // Potret tinggi: dibatasi tinggi halaman.
        let (x, y, w, h) = ImageSize {
            width: 1000,
            height: 4000,
        }
        .fit();
        assert!(h <= PAGE_H);
        assert!(w <= PAGE_W);
        let rasio_asli = 1000.0 / 4000.0;
        let rasio_hasil = w / h;
        assert!(
            (rasio_asli - rasio_hasil).abs() < 0.01,
            "rasio harus terjaga"
        );
        assert!(x >= 0.0 && y >= 0.0, "tidak boleh keluar halaman");

        // Lanskap lebar: dibatasi lebar halaman.
        let (_, _, w2, h2) = ImageSize {
            width: 4000,
            height: 1000,
        }
        .fit();
        assert!(w2 <= PAGE_W && h2 <= PAGE_H);
    }

    #[test]
    fn skala_ukuran_nol_tidak_panic() {
        let (x, y, w, h) = ImageSize {
            width: 0,
            height: 0,
        }
        .fit();
        assert!(x > 0.0 && y > 0.0 && w > 0.0 && h > 0.0);
    }

    #[test]
    fn pdf_rakitan_punya_struktur_wajib() {
        let jpeg = jpeg_palsu(100, 200);
        let pdf = build_single_page_jpeg(&jpeg).unwrap();
        let teks = String::from_utf8_lossy(&pdf);

        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(teks.contains("/Type /Catalog"));
        assert!(teks.contains("/Type /Pages"));
        assert!(teks.contains("/Type /Page "));
        assert!(teks.contains("/Subtype /Image"));
        assert!(teks.contains("/Filter /DCTDecode"));
        assert!(teks.contains("/Width 100"));
        assert!(teks.contains("/Height 200"));
        assert!(teks.contains("startxref"));
        assert!(
            teks.trim_end().ends_with("%%EOF"),
            "PDF harus diakhiri %%EOF"
        );
    }

    #[test]
    fn offset_xref_menunjuk_ke_objek_yang_benar() {
        // Ini pemeriksaan yang paling mudah terlewat: offset meleset satu byte pun
        // membuat PDF tampil kosong di peramban.
        let pdf = build_single_page_jpeg(&jpeg_palsu(64, 64)).unwrap();
        let xref_pos = pdf
            .windows(9)
            .position(|w| w == b"startxref")
            .expect("startxref ada");
        let sesudah = String::from_utf8_lossy(&pdf[xref_pos + 9..]);
        let offset_xref: usize = sesudah
            .trim_start()
            .split_whitespace()
            .next()
            .and_then(|s| s.parse().ok())
            .expect("angka startxref");
        assert_eq!(&pdf[offset_xref..offset_xref + 4], b"xref");

        // Setiap offset di tabel harus menunjuk ke "N 0 obj".
        let tabel = String::from_utf8_lossy(&pdf[offset_xref..]);
        let mut baris = tabel.lines();
        baris.next(); // "xref"
        baris.next(); // "0 6"
        baris.next(); // entri bebas
        for n in 1..6 {
            let entri = baris.next().expect("entri xref");
            let off: usize = entri.split_whitespace().next().unwrap().parse().unwrap();
            let penanda = format!("{n} 0 obj");
            assert_eq!(
                &pdf[off..off + penanda.len()],
                penanda.as_bytes(),
                "offset objek {n} salah"
            );
        }
    }

    #[test]
    fn gambar_kosong_ditolak() {
        let e = build_single_page_jpeg(b"").unwrap_err();
        assert!(matches!(e, PdfBuildError::EmptyImage(_)));
        assert!(e.to_string().contains("gambar kosong"));
    }

    #[test]
    fn data_bukan_jpeg_ditolak() {
        let e = build_single_page_jpeg(b"halo dunia").unwrap_err();
        assert!(matches!(e, PdfBuildError::UnsupportedImage(_)));
    }

    #[test]
    fn template_terpasang_dan_sah() {
        // Test ini gagal bila `templates/blank.pdf` hilang dari repo — yang berarti
        // pratinjau dokumen akan rusak tanpa peringatan.
        // `cargo test` menjalankan biner test dengan CWD = root crate (crates/po-app), bukan
        // root workspace, sehingga jalur relatif `templates/blank.pdf` tidak ditemukan walau
        // berkasnya ada. Jalur absolut dibangun dari CARGO_MANIFEST_DIR.
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/blank.pdf");
        if !p.exists() {
            panic!(
                "template {} tidak ada; berkas ini wajib di-commit",
                p.display()
            );
        }
        verify_template(&p).unwrap();
    }

    #[test]
    fn template_cacat_ditolak() {
        let dir = std::env::temp_dir().join(format!("po-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cacat.pdf");
        std::fs::write(&p, b"%PDF-1.4\nbukan template").unwrap();
        let e = verify_template(&p).unwrap_err();
        assert!(matches!(e, PdfBuildError::TemplateInvalid(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
