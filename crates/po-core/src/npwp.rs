//! Normalisasi NPWP (Nomor Pokok Wajib Pajak).
//!
//! NPWP lama berjumlah 15 digit dengan format `00.000.000.0-000.000`.
//! Sejak 2024 NPWP orang pribadi memakai NIK (16 digit), sedangkan badan usaha
//! tetap memakai 15 digit. Modul ini menerima kedua bentuk dan **menolak** menebak
//! bila jumlah digitnya tidak tepat — NPWP salah akan menggabungkan data dua vendor.

/// Hasil normalisasi NPWP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpwpResult {
    /// NPWP badan usaha, 15 digit, sudah terformat baku.
    Standard(String),
    /// 16 digit — kemungkinan NPWP/NIK orang pribadi.
    NikBased(String),
    /// Tidak ada digit sama sekali.
    Empty,
    /// Ada digit tetapi jumlahnya tidak 15/16 — kemungkinan salah baca OCR.
    InvalidLength(usize),
}

impl NpwpResult {
    /// Bentuk yang layak disimpan ke database (hanya yang valid).
    pub fn as_storable(&self) -> Option<&str> {
        match self {
            NpwpResult::Standard(s) | NpwpResult::NikBased(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.as_storable().is_some()
    }
}

fn digits_of(input: &str) -> String {
    input.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// Normalisasi NPWP ke format baku `00.000.000.0-000.000`.
///
/// Menerima input dengan atau tanpa tanda baca: `012345678012000`,
/// `01.234.567.8-012.000`, `01 234 567 8 012 000`.
pub fn normalize_npwp(input: &str) -> NpwpResult {
    let digits = digits_of(input);
    match digits.len() {
        0 => NpwpResult::Empty,
        15 => {
            let d = &digits;
            NpwpResult::Standard(format!(
                "{}.{}.{}.{}-{}.{}",
                &d[0..2],
                &d[2..5],
                &d[5..8],
                &d[8..9],
                &d[9..12],
                &d[12..15]
            ))
        }
        16 => NpwpResult::NikBased(digits),
        n => NpwpResult::InvalidLength(n),
    }
}

/// Apakah string tampak seperti NPWP (untuk memilih kandidat field saat parsing teks)?
pub fn looks_like_npwp(input: &str) -> bool {
    let digits = digits_of(input);
    (digits.len() == 15 || digits.len() == 16) && input.chars().filter(|c| *c == '.').count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_baku_dari_digit_polos() {
        assert_eq!(
            normalize_npwp("012345678012000"),
            NpwpResult::Standard("01.234.567.8-012.000".to_string())
        );
    }

    #[test]
    fn input_sudah_terformat_tetap_idempoten() {
        let once = normalize_npwp("01.234.567.8-012.000");
        let twice = normalize_npwp(once.as_storable().unwrap());
        assert_eq!(once, twice);
    }

    #[test]
    fn pemisah_bervariasi() {
        for input in [
            "01 234 567 8 012 000",
            "01-234-567-8-012-000",
            " 01.234.567.8-012.000 ",
            "NPWP: 01.234.567.8-012.000",
        ] {
            assert_eq!(
                normalize_npwp(input),
                NpwpResult::Standard("01.234.567.8-012.000".to_string()),
                "gagal untuk input: {input}"
            );
        }
    }

    #[test]
    fn nik_16_digit_dikenali() {
        let r = normalize_npwp("3173010101900001");
        assert_eq!(r, NpwpResult::NikBased("3173010101900001".to_string()));
        assert!(r.is_valid());
    }

    #[test]
    fn salah_baca_ocr_ditolak_bukan_ditebak() {
        // 14 digit: kemungkinan satu digit hilang → JANGAN dipaksa jadi 15
        assert_eq!(
            normalize_npwp("01234567801200"),
            NpwpResult::InvalidLength(14)
        );
        // 17 digit: kemungkinan satu digit dobel. NPWP badan usaha adalah 15 digit; 16 digit
        // (`NikBased`) adalah NPWP/NIK orang pribadi yang sah, sedangkan 17 digit **bukan**
        // keduanya. Versi sebelumnya mengharapkan `InvalidLength(17)` dari input 16 digit —
        // angka harapan itu yang salah, bukan kodenya (16 digit memang `NikBased`).
        assert_eq!(
            normalize_npwp("01234567801200012"),
            NpwpResult::InvalidLength(17)
        );
        assert_eq!(
            normalize_npwp("0123456780120001"),
            NpwpResult::NikBased("0123456780120001".into())
        );
        assert!(!normalize_npwp("01234567801200").is_valid());
        assert_eq!(normalize_npwp("01234567801200").as_storable(), None);
    }

    #[test]
    fn kosong() {
        assert_eq!(normalize_npwp(""), NpwpResult::Empty);
        assert_eq!(normalize_npwp("NPWP: -"), NpwpResult::Empty);
    }

    #[test]
    fn deteksi_kandidat() {
        assert!(looks_like_npwp("01.234.567.8-012.000"));
        assert!(!looks_like_npwp("12345678012000")); // tanpa titik, kemungkinan nomor lain
    }
}
