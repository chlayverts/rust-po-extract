//! Parser tanggal Indonesia.
//!
//! Dokumen PO memakai banyak format: `20/11/2026`, `20-11-2026`, `20 November 2026`,
//! `20 Nop 2026`, dan kadang format Amerika `11/20/2026`. Parser ini memilih interpretasi
//! yang paling masuk akal dan **tidak pernah panic** pada input aneh hasil OCR.

use chrono::{Datelike, NaiveDate};

/// Peta awal nama bulan (Indonesia & Inggris) → nomor bulan.
///
/// Memakai pencocokan awalan 3 huruf karena OCR sering memotong nama bulan
/// (`Nopember` → `Nop`, `Agustus` → `Agt`, `Desember` → `Des`).
fn month_to_number(token: &str) -> Option<u32> {
    let t = token.trim().trim_end_matches(['.', ',']).to_lowercase();
    if t.chars().count() < 3 {
        return None;
    }
    let p: String = t.chars().take(3).collect();
    let n = match p.as_str() {
        "jan" => 1,
        "feb" | "peb" => 2,
        "mar" => 3,
        "apr" => 4,
        "mei" | "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "agu" | "ags" | "agt" | "aug" => 8,
        "sep" => 9,
        "okt" | "oct" => 10,
        "nov" | "nop" => 11,
        "des" | "dec" => 12,
        _ => return None,
    };
    Some(n)
}

/// Apakah token berupa angka 1–4 digit?
fn as_num(token: &str) -> Option<u32> {
    let t = token.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if t.len() > 4 {
        return None;
    }
    t.parse().ok()
}

/// Tebak tahun 2 digit: `26` → 2026, `99` → 1999.
fn expand_year(y: u32) -> u32 {
    if y >= 100 {
        y
    } else if y <= 69 {
        2000 + y
    } else {
        1900 + y
    }
}

fn build(y: u32, m: u32, d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(y as i32, m, d)
}

/// Parse tanggal dari teks bebas. Mengembalikan `None` bila tidak dikenali —
/// *tidak* menebak tanggal hari ini, karena tanggal PO yang salah lebih berbahaya daripada null.
pub fn parse_date(input: &str) -> Option<NaiveDate> {
    let mut s = input.trim().to_string();
    if s.is_empty() {
        return None;
    }

    // Buang nama hari di depan: "Senin, 20 November 2026"
    if let Some(idx) = s.find(',') {
        let head = s[..idx].trim();
        let first_token = head.split_whitespace().next().unwrap_or("");
        let is_day_name = !head.is_empty()
            && head
                .chars()
                .all(|c| c.is_alphabetic() || c.is_whitespace() || c == '.' || c == '-')
            && as_num(first_token).is_none()
            && month_to_number(first_token).is_none();
        if is_day_name {
            s = s[idx + 1..].trim().to_string();
        }
    }

    // Buang jam di belakang: "20/11/2026 14:35" atau "20/11/2026 14.35 WIB"
    if let Some(idx) = s.find(':') {
        let candidate = s[..idx].trim();
        if candidate.chars().any(|c| c.is_ascii_digit()) {
            s = candidate.to_string();
        }
    }

    let tokens: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | '/' | '-' | ','))
        .filter(|t| !t.is_empty())
        .collect();

    if tokens.is_empty() {
        return None;
    }

    // Bentuk A: DD <bulan> YYYY  (paling umum pada PO Indonesia)
    if tokens.len() >= 3 {
        if let (Some(d), Some(m), Some(y)) = (
            as_num(tokens[0]),
            month_to_number(tokens[1]),
            as_num(tokens[2]),
        ) {
            if let Some(date) = build(expand_year(y), m, d) {
                return Some(date);
            }
        }
        // Bentuk B: <bulan> DD, YYYY
        if let (Some(m), Some(d), Some(y)) = (
            month_to_number(tokens[0]),
            as_num(tokens[1]),
            as_num(tokens[2]),
        ) {
            if let Some(date) = build(expand_year(y), m, d) {
                return Some(date);
            }
        }
    }

    // Bentuk C: semua angka, dipisah `/`, `-`, atau `.`
    let nums: Vec<u32> = tokens.iter().filter_map(|t| as_num(t)).collect();
    if nums.len() >= 3 {
        // Rangkai token 8 digit menjadi (hari, bulan, tahun).
        let mut parts: Vec<u32> = Vec::with_capacity(3);
        for n in &nums {
            if *n >= 10_000_000 {
                // YYYYMMDD: 20.112.026 terbaca sebagai satu angka 20112026
                if *n <= 99_999_999 {
                    let s = n.to_string();
                    if s.len() == 8 {
                        let a: u32 = s[0..4].parse().unwrap_or(0);
                        let b: u32 = s[4..6].parse().unwrap_or(0);
                        let c: u32 = s[6..8].parse().unwrap_or(0);
                        if (1900..=2100).contains(&a) {
                            parts.extend([c, b, a]);
                            continue;
                        }
                        let d1: u32 = s[0..2].parse().unwrap_or(0);
                        let m1: u32 = s[2..4].parse().unwrap_or(0);
                        let y1: u32 = s[4..8].parse().unwrap_or(0);
                        parts.extend([d1, m1, y1]);
                        continue;
                    }
                }
                continue;
            }
            parts.push(*n);
        }

        if parts.len() >= 3 {
            // Tiga interpretasi, dicoba berurutan. Urutan ini penting:
            // DD/MM/YYYY diutamakan karena konteks dokumen Indonesia, sedangkan
            // MM/DD/YYYY hanya dipakai bila interpretasi pertama mustahil
            // (mis. "12/25/2026" — 25 tidak mungkin bulan).
            let candidates: [(u32, u32, u32); 3] = [
                (parts[2], parts[1], parts[0]), // DD/MM/YYYY
                (parts[0], parts[1], parts[2]), // YYYY/MM/DD
                (parts[2], parts[0], parts[1]), // MM/DD/YYYY
            ];
            for (y, m, d) in candidates {
                let y = expand_year(y);
                if (1900..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
                    if let Some(date) = build(y, m, d) {
                        return Some(date);
                    }
                }
            }
        }
    }

    // Bentuk D: 8 digit menempel "20261120" atau "20112026"
    if tokens.len() == 1 && tokens[0].len() == 8 && tokens[0].chars().all(|c| c.is_ascii_digit()) {
        let t = tokens[0];
        let (p1, p2, p3) = (
            t[0..4].parse::<u32>().ok()?,
            t[4..6].parse::<u32>().ok()?,
            t[6..8].parse::<u32>().ok()?,
        );
        if let Some(d) = build(p1, p2, p3) {
            return Some(d);
        }
        let (d1, m1, y1) = (
            t[0..2].parse::<u32>().ok()?,
            t[2..4].parse::<u32>().ok()?,
            t[4..8].parse::<u32>().ok()?,
        );
        return build(y1, m1, d1);
    }

    None
}

/// Parse tanggal lalu kembalikan format ISO-8601 (`YYYY-MM-DD`).
pub fn parse_date_iso(input: &str) -> Option<String> {
    parse_date(input).map(|d| d.format("%Y-%m-%d").to_string())
}

/// Validasi tanggal PO terhadap tanggal hari ini.
///
/// PO tidak boleh bertanggal masa depan (kecuali toleransi zona waktu/server),
/// dan tidak boleh terlalu lampau — batas 10 tahun dipakai agar salah baca tahun
/// (`2026` terbaca `2016`) tertangkap.
pub fn is_plausible_po_date(date: NaiveDate, today: NaiveDate, future_tolerance_days: i64) -> bool {
    let delta_future = date.signed_duration_since(today).num_days();
    if delta_future > future_tolerance_days {
        return false;
    }
    let delta_past = today.signed_duration_since(date).num_days();
    delta_past <= 3650
}

/// Jarak hari dari hari ini (positif = masa depan), untuk pesan validasi.
pub fn days_from_today(date: NaiveDate, today: NaiveDate) -> i64 {
    date.signed_duration_since(today).num_days()
}

/// `20 November 2026` — untuk tampilan antarmuka, bukan untuk penyimpanan.
pub fn format_date_id(date: NaiveDate) -> String {
    const NAMES: [&str; 12] = [
        "Januari",
        "Februari",
        "Maret",
        "April",
        "Mei",
        "Juni",
        "Juli",
        "Agustus",
        "September",
        "Oktober",
        "November",
        "Desember",
    ];
    let month = NAMES[(date.month0() as usize).min(11)];
    format!("{} {} {}", date.day(), month, date.year())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn format_indonesia_eksplisit() {
        assert_eq!(parse_date("20 November 2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20 Nopember 2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("1 Januari 2026"), Some(d(2026, 1, 1)));
        assert_eq!(parse_date("05 Agustus 2025"), Some(d(2025, 8, 5)));
        assert_eq!(parse_date("20 Nop 2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20 Nov. 2026"), Some(d(2026, 11, 20)));
    }

    #[test]
    fn format_angka_indonesia_ddmmyyyy() {
        assert_eq!(parse_date("20/11/2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20-11-2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20.11.2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("1/2/2026"), Some(d(2026, 2, 1)));
    }

    #[test]
    fn hari_dan_bulan_tidak_ambigu_terdeteksi() {
        // 25 tidak mungkin bulan → pasti hari
        assert_eq!(parse_date("25/12/2026"), Some(d(2026, 12, 25)));
        // 12/25/2026 → 25 pasti hari (format AS)
        assert_eq!(parse_date("12/25/2026"), Some(d(2026, 12, 25)));
    }

    #[test]
    fn format_iso_dan_tahun_di_depan() {
        assert_eq!(parse_date("2026-11-20"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("2026/11/20"), Some(d(2026, 11, 20)));
    }

    #[test]
    fn tahun_dua_digit_diperluas() {
        assert_eq!(parse_date("20/11/26"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20 November 26"), Some(d(2026, 11, 20)));
    }

    #[test]
    fn noise_ocr_nama_hari_dan_jam() {
        assert_eq!(parse_date("Senin, 20 November 2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20/11/2026 14:35"), Some(d(2026, 11, 20)));
        assert_eq!(
            parse_date("Kamis 20/11/2026 14.35 WIB"),
            Some(d(2026, 11, 20))
        );
    }

    #[test]
    fn format_bulan_di_depan_dan_inggris() {
        assert_eq!(parse_date("November 20, 2026"), Some(d(2026, 11, 20)));
        assert_eq!(parse_date("20 October 2025"), Some(d(2025, 10, 20)));
    }

    #[test]
    fn tanggal_tidak_valid_harus_none() {
        assert_eq!(parse_date("31/02/2026"), None); // 31 Februari tidak ada
        assert_eq!(parse_date("abc def"), None);
        assert_eq!(parse_date(""), None);
        assert_eq!(parse_date("99/99/9999"), None);
        assert_eq!(parse_date("Nomor PO"), None);
    }

    #[test]
    fn iso_helper() {
        assert_eq!(
            parse_date_iso("20 November 2026").as_deref(),
            Some("2026-11-20")
        );
        assert_eq!(parse_date_iso("tidak ada"), None);
    }

    #[test]
    fn plausibilitas_tanggal_po() {
        let today = d(2026, 12, 2);
        assert!(is_plausible_po_date(d(2026, 11, 20), today, 1));
        assert!(!is_plausible_po_date(d(2027, 6, 1), today, 1)); // jauh di masa depan
        assert!(!is_plausible_po_date(d(2010, 1, 1), today, 1)); // terlalu lampau
        assert_eq!(days_from_today(d(2026, 11, 20), today), -12);
    }

    #[test]
    fn format_tampilan_indonesia() {
        assert_eq!(format_date_id(d(2026, 11, 20)), "20 November 2026");
        assert_eq!(format_date_id(d(2026, 1, 1)), "1 Januari 2026");
    }
}
