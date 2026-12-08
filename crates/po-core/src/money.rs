//! Tipe uang dan parser angka.
//!
//! Dokumen PO Indonesia memakai konvensi: titik = pemisah ribuan, koma = desimal
//! (`1.250.000,00`). Dokumen dari vendor asing bisa memakai kebalikannya
//! (`1,250,000.00`). Parser di sini harus menangani keduanya karena teks berasal dari OCR
//! dan formatnya tidak pernah konsisten.

use serde::{Deserialize, Serialize};

/// Nominal rupiah. Satuan terkecil = 1 rupiah (tidak ada sen pada PO).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct Rupiah(pub i64);

impl Rupiah {
    pub const ZERO: Rupiah = Rupiah(0);

    pub const fn new(v: i64) -> Self {
        Rupiah(v)
    }

    pub const fn as_i64(self) -> i64 {
        self.0
    }

    /// Bandingkan dua nominal dengan toleransi.
    ///
    /// PO hasil OCR sering selisih 1 rupiah karena pembulatan pada dokumen aslinya,
    /// sehingga perbandingan `==` terlalu keras dan menghasilkan *false alarm*.
    pub fn same_value(self, other: Rupiah, tolerance: i64) -> bool {
        (self.0 - other.0).abs() <= tolerance.abs()
    }

    /// Toleransi standar: 1 rupiah, atau 1% untuk nominal besar (pembulatan vendor).
    pub fn tolerance(self) -> i64 {
        std::cmp::max(1, (self.0 as f64 * 0.01).abs() as i64)
    }
}

impl std::ops::Add for Rupiah {
    type Output = Rupiah;
    fn add(self, rhs: Rupiah) -> Rupiah {
        Rupiah(self.0.saturating_add(rhs.0))
    }
}

impl std::ops::Sub for Rupiah {
    type Output = Rupiah;
    fn sub(self, rhs: Rupiah) -> Rupiah {
        Rupiah(self.0.saturating_sub(rhs.0))
    }
}

impl std::iter::Sum for Rupiah {
    fn sum<I: Iterator<Item = Rupiah>>(iter: I) -> Rupiah {
        iter.fold(Rupiah::ZERO, |a, b| a + b)
    }
}

impl std::fmt::Display for Rupiah {
    /// Format Indonesia: `Rp 1.250.000` (tanda minus di depan).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rp {}", format_thousands(self.0))
    }
}

/// Format bilangan bulat dengan pemisah ribuan titik: `-1250000` → `-1.250.000`.
pub fn format_thousands(v: i64) -> String {
    let negative = v < 0;
    let digits = v.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    if negative {
        format!("-{out}")
    } else {
        out
    }
}

/// Cari indeks byte pemisah desimal pada string yang hanya berisi digit + `.` + `,`.
///
/// Aturan (didokumentasikan agar bisa dipertahankan saat sidang):
/// - bila `.` dan `,` keduanya ada → yang **paling akhir** adalah desimal;
/// - bila hanya satu jenis dan muncul > 1 kali → semuanya pemisah ribuan;
/// - bila hanya satu jenis dan muncul 1 kali:
///   - 0 digit di belakang → pemisah ribuan yang tersisa (`1.` → 1)
///   - 3 digit di belakang → pemisah ribuan (`12.500` → 12500, konvensi Indonesia)
///   - 1–2 digit di belakang → desimal (`1.25` → 1, dibulatkan ke rupiah)
///   - ≥ 4 digit di belakang → pemisah ribuan yang aneh (`1.2345` → 12345)
fn decimal_separator_pos(raw: &str) -> Option<usize> {
    let dot = raw.rfind('.');
    let comma = raw.rfind(',');
    match (dot, comma) {
        (Some(d), Some(c)) => Some(std::cmp::max(d, c)),
        (Some(d), None) => {
            if raw.matches('.').count() > 1 {
                None
            } else {
                classify_single(raw, d)
            }
        }
        (None, Some(c)) => {
            if raw.matches(',').count() > 1 {
                None
            } else {
                classify_single(raw, c)
            }
        }
        (None, None) => None,
    }
}

fn classify_single(raw: &str, pos: usize) -> Option<usize> {
    let after_len = raw[pos + 1..]
        .chars()
        .filter(|c| c.is_ascii_digit())
        .count();
    match after_len {
        0 => None,
        1 | 2 => Some(pos),
        _ => None,
    }
}

fn is_negative_prefix(s: &str) -> bool {
    let first_digit = s
        .char_indices()
        .find(|(_, c)| c.is_ascii_digit())
        .map(|(i, _)| i);
    let prefix = match first_digit {
        Some(i) => &s[..i],
        None => return s.trim_start().starts_with('('),
    };
    prefix.contains('-') || prefix.contains('(') || s.trim_start().starts_with('(')
}

/// Parse nominal rupiah dari teks bebas hasil OCR.
///
/// Menerima: `Rp 1.250.000,00`, `1.250.000,-`, `1,250,000.00`, `(1.250.000)`, `IDR 1250000`.
/// Mengembalikan `None` bila tidak ada digit sama sekali — pemanggil **wajib** memperlakukan
/// `None` sebagai "tidak terbaca" (null), bukan sebagai 0.
pub fn parse_rupiah(input: &str) -> Option<Rupiah> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    let negative = is_negative_prefix(s);

    let mut raw = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' || c == ',' {
            raw.push(c);
        }
    }
    if !raw.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }

    let digits_only: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();

    let value = match decimal_separator_pos(&raw) {
        Some(pos) => {
            let int_digits: String = raw[..pos].chars().filter(|c| c.is_ascii_digit()).collect();
            let frac_digits: String = raw[pos + 1..]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            if frac_digits.is_empty() {
                digits_only.parse::<i64>().ok()?
            } else {
                let scale = 10i64.pow(frac_digits.len() as u32);
                let int_part: i64 = if int_digits.is_empty() {
                    0
                } else {
                    int_digits.parse().ok()?
                };
                let frac_part: i64 = frac_digits.parse().ok()?;
                let numerator = int_part.saturating_mul(scale).saturating_add(frac_part);
                // pembulatan ke rupiah terdekat
                (numerator + scale / 2) / scale
            }
        }
        None => digits_only.parse::<i64>().ok()?,
    };

    Some(Rupiah(if negative { -value } else { value }))
}

/// Parse kuantitas (boleh desimal, mis. `2,5 kg`).
///
/// Berbeda dari [`parse_rupiah`], di sini aturannya mengikuti konvensi Indonesia:
/// - `,` selalu desimal (`2,5` → 2,5);
/// - `.` dianggap pemisah **ribuan** bila diikuti tepat 3 digit (`1.000` → 1000),
///   dan dianggap desimal bila diikuti 1–2 digit (`0.75` → 0,75).
///
/// Alasan: qty pada PO Indonesia memakai titik sebagai ribuan, sedangkan satuan berat
/// kadang ditulis dengan titik desimal. Hasil ini dipakai hanya untuk qty, bukan uang.
pub fn parse_qty(input: &str) -> Option<f64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    let mut raw = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' || c == ',' {
            raw.push(c);
        }
    }
    if !raw.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }

    let dot = raw.rfind('.');
    let comma = raw.rfind(',');
    let dec = match (dot, comma) {
        // kedua jenis ada: yang terakhir adalah desimal
        (Some(d), Some(c)) => Some(std::cmp::max(d, c)),
        // hanya koma: desimal (konvensi Indonesia)
        (None, Some(c)) => Some(c),
        // hanya titik: ribuah bila 3 digit di belakang, selain itu desimal
        (Some(d), None) => {
            let after = raw[d + 1..].chars().filter(|c| c.is_ascii_digit()).count();
            if after == 3 && d > 0 {
                None
            } else if (1..=2).contains(&after) {
                Some(d)
            } else {
                None
            }
        }
        (None, None) => None,
    };

    let normalized = match dec {
        Some(pos) => {
            let int_part: String = raw[..pos].chars().filter(|c| c.is_ascii_digit()).collect();
            let frac_part: String = raw[pos + 1..]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            let int_part = if int_part.is_empty() {
                "0".to_string()
            } else {
                int_part
            };
            if frac_part.is_empty() {
                int_part
            } else {
                format!("{int_part}.{frac_part}")
            }
        }
        None => raw.chars().filter(|c| c.is_ascii_digit()).collect(),
    };

    let qty = normalized.parse::<f64>().ok()?;
    // Tanda negatif dibuang oleh penyaring digit di atas (`-1` menjadi `1`). Qty negatif
    // tidak bermakna — dan pemanggil (form review) justru memvalidasi `q < 0.0` — tetapi
    // tanpa pemeriksaan ini nilai negatif diam-diam menjadi positif, sehingga data salah
    // lolos seolah sah. Lebih jujur menolaknya di sini.
    if s.contains('-') || s.starts_with('(') {
        return None;
    }
    Some(qty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rupiah_konvensi_indonesia() {
        assert_eq!(parse_rupiah("1.250.000,00"), Some(Rupiah(1_250_000)));
        assert_eq!(parse_rupiah("Rp 1.250.000,-"), Some(Rupiah(1_250_000)));
        assert_eq!(parse_rupiah("Rp1.250.000"), Some(Rupiah(1_250_000)));
        assert_eq!(parse_rupiah("12.500"), Some(Rupiah(12_500)));
        assert_eq!(parse_rupiah("2.227.700"), Some(Rupiah(2_227_700)));
    }

    #[test]
    fn parse_rupiah_konvensi_inggris() {
        assert_eq!(parse_rupiah("1,250,000.00"), Some(Rupiah(1_250_000)));
        assert_eq!(parse_rupiah("1,000.50"), Some(Rupiah(1_001)));
    }

    #[test]
    fn parse_rupiah_pembulatan_desimal() {
        assert_eq!(parse_rupiah("1.25"), Some(Rupiah(1)));
        assert_eq!(parse_rupiah("2.50"), Some(Rupiah(3)));
        assert_eq!(parse_rupiah("0,99"), Some(Rupiah(1)));
    }

    #[test]
    fn parse_rupiah_negatif_dan_kurung() {
        assert_eq!(parse_rupiah("-1.500.000"), Some(Rupiah(-1_500_000)));
        assert_eq!(parse_rupiah("(1.500.000)"), Some(Rupiah(-1_500_000)));
        assert_eq!(parse_rupiah("Rp -250.000"), Some(Rupiah(-250_000)));
    }

    #[test]
    fn parse_rupiah_tidak_terbaca_harus_none_bukan_nol() {
        assert_eq!(parse_rupiah(""), None);
        assert_eq!(parse_rupiah("   "), None);
        assert_eq!(parse_rupiah("N/A"), None);
        assert_eq!(parse_rupiah("---"), None);
        assert_eq!(parse_rupiah("."), None);
        // krusial: "tidak terbaca" TIDAK BOLEH menjadi 0, karena 0 adalah nilai valid untuk ongkir
        assert_ne!(parse_rupiah("N/A"), Some(Rupiah(0)));
    }

    #[test]
    fn parse_qty_desimal() {
        assert_eq!(parse_qty("2,5"), Some(2.5));
        assert_eq!(parse_qty("0.75"), Some(0.75));
        assert_eq!(parse_qty("100 meter"), Some(100.0));
        assert_eq!(parse_qty("1.000 pcs"), Some(1000.0));
        assert_eq!(parse_qty("abc"), None);
        // Tanda negatif harus ditolak, bukan diam-diam menjadi positif: `-1` pernah
        // terbaca `1` sehingga validasi "qty tidak boleh negatif" tidak pernah tercapai.
        assert_eq!(parse_qty("-1"), None);
        assert_eq!(parse_qty("-2,5"), None);
        assert_eq!(parse_qty("(3)"), None);
    }

    #[test]
    fn format_thousands_indonesia() {
        assert_eq!(format_thousands(1_250_000), "1.250.000");
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1000), "1.000");
        assert_eq!(format_thousands(-1_500_000), "-1.500.000");
        assert_eq!(Rupiah(1_250_000).to_string(), "Rp 1.250.000");
    }

    #[test]
    fn same_value_dengan_toleransi() {
        assert!(Rupiah(1_000_000).same_value(Rupiah(1_000_001), 1));
        assert!(!Rupiah(1_000_000).same_value(Rupiah(1_000_002), 1));
        assert!(Rupiah(1_000_000).same_value(Rupiah(1_009_000), Rupiah(1_000_000).tolerance()));
    }

    #[test]
    fn penjumlahan_tidak_kehilangan_presisi() {
        let total: Rupiah = vec![Rupiah(1_250_000), Rupiah(1_020_000)].into_iter().sum();
        assert_eq!(total, Rupiah(2_270_000));
        assert_eq!(total - Rupiah(270_000), Rupiah(2_000_000));
    }
}
