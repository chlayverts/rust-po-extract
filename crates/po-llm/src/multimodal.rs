//! # multimodal — jalur LLM langsung dari gambar (E4)
//!
//! `docs/06` §2 meminta perbandingan **OCR→LLM teks** melawan **LLM multimodal langsung**.
//! Tanpa jalur kedua, pertanyaan penguji "kenapa tidak langsung kirim gambarnya saja?" tidak
//! punya jawaban berbasis data.
//!
//! ## Yang dilakukan modul ini (dan yang tidak)
//!
//! - Hanya **penyandian** gambar menjadi data URI base64 — tanpa dependensi baru, karena
//!   base64 mudah ditulis dengan benar dan mudah diuji.
//! - Tidak ada resize/kompresi otomatis. Mengubah gambar diam-diam akan membuat hasil E4
//!   tidak dapat dibandingkan dengan jalur OCR yang memakai berkas asli. Kompresi (bila
//!   perlu) dilakukan pemanggil secara eksplisit, dan ukurannya dilaporkan.
//!
//! ## Batas ukuran
//!
//! Penyedia punya batas ukuran gambar (OpenAI ±20 MB per gambar setelah base64, Gemini
//! ±20 MB permintaan). [`MAX_IMAGE_BYTES`] jauh di bawah itu dan **diperiksa sebelum**
//! permintaan dikirim, supaya percobaan E4 tidak gagal karena 413 setelah menghabiskan
//! waktu dan token.

/// Batas ukuran berkas gambar yang dikirim (byte mentah, sebelum base64).
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Tebak MIME dari isi berkas (bukan dari ekstensi — ekstensi sering salah).
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// Periksa kelayakan gambar sebelum dikirim; kembalikan MIME-nya.
pub fn validate_image(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("berkas gambar kosong".to_string());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "gambar {} MB melebihi batas {} MB untuk masukan multimodal",
            bytes.len() / (1024 * 1024),
            MAX_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    sniff_mime(bytes).ok_or_else(|| {
        "format gambar tidak dikenali (hanya PNG/JPEG/WebP yang dapat dikirim ke model vision)"
            .to_string()
    })
}

/// Data URI base64: `data:image/png;base64,iVBORw0...`.
pub fn data_uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64_encode(bytes))
}

/// Base64 standar (RFC 4648, dengan padding).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);

    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_sesuai_vektor_rfc4648() {
        // Vektor uji dari RFC 4648 §10.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn mime_ditebak_dari_isi_bukan_ekstensi() {
        assert_eq!(sniff_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(
            sniff_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
            Some("image/png")
        );
        assert_eq!(
            sniff_mime(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(sniff_mime(b"bukan gambar"), None);
    }

    #[test]
    fn gambar_kosong_dan_terlalu_besar_ditolak_sebelum_dikirim() {
        assert!(validate_image(&[]).unwrap_err().contains("kosong"));

        let besar = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut besar = besar;
        besar.resize(MAX_IMAGE_BYTES + 1, 0);
        let e = validate_image(&besar).unwrap_err();
        assert!(e.contains("melebihi batas"), "pesan: {e}");
    }

    #[test]
    fn data_uri_memuat_mime_dan_payload() {
        let uri = data_uri("image/png", b"foo");
        assert_eq!(uri, "data:image/png;base64,Zm9v");
    }
}
