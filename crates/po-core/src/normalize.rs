//! Normalisasi teks: nomor PO, nama supplier, satuan barang, dan pembersihan artifact OCR.

/// Bersihkan artifact OCR umum: spasi ganda, kutip "pintar", karakter kontrol.
///
/// Sengaja **tidak** menghapus tanda baca umum, karena sebagian bermakna
/// (mis. `/` pada nomor PO, `-` pada NPWP).
pub fn clean_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_was_space = false;
    for ch in input.chars() {
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            '\u{00A0}' | '\u{2009}' | '\u{202F}' | '\t' | '\r' | '\n' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }
        out.push(mapped);
    }
    out.trim().to_string()
}

/// Normalisasi nomor PO.
///
/// Contoh: `po 2026/00123` → `PO/2026/00123`, `PO-2026-123` → `PO/2026/123`,
/// `No. PO: PO/2026/00123` → `PO/2026/00123` (label di depan dibuang).
///
/// Bila pola baku `PREFIX/TAHUN/URUTAN` tidak dikenali, grup digabung dengan `/` —
/// tidak dipaksa ke pola tertentu, karena nomor dokumen yang dikarang lebih berbahaya
/// daripada nomor yang tidak rapi.
pub fn normalize_po_number(input: &str) -> Option<String> {
    let cleaned = clean_text(input);
    if cleaned.is_empty() {
        return None;
    }

    let upper = cleaned.to_uppercase();
    let filtered: String = upper
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '.' | ' '))
        .collect();

    // Pecah menjadi grup alfanumerik ("PO/2026/00123" -> ["PO", "2026", "00123"]).
    // Spasi **wajib** diperlakukan sebagai pemisah: `lowercase`/pembersihan sebelumnya
    // sudah mengganti pemisah lain dengan spasi, jadi tanpa ini "INV 2026 0012" menjadi
    // satu grup ("INV20260012") dan pola baku tidak pernah dikenali.
    let mut groups: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in filtered.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    if groups.is_empty() {
        return None;
    }

    // Tanpa digit tidak mungkin nomor PO (mis. label "NO PO")
    if !groups.iter().any(|g| g.chars().any(|c| c.is_ascii_digit())) {
        return None;
    }

    if let Some(canonical) = canonical_from_groups(&groups) {
        return Some(canonical);
    }

    // Fallback: seragamkan seluruh pemisah menjadi '/'. `groups` tidak mungkin kosong
    // (sudah dijaga `is_empty()` di atas) sehingga `join` selalu menghasilkan string sah.
    Some(groups.join("/"))
}

/// Susun `PREFIX/TAHUN/URUTAN` dari grup token.
///
/// `PREFIX` diambil dari grup huruf **terakhir sebelum** tahun, sehingga label di depan
/// seperti `No. PO` tidak ikut terbawa. `URUTAN` adalah grup 3–6 digit setelah tahun.
fn canonical_from_groups(groups: &[String]) -> Option<String> {
    let year_idx = groups.iter().position(|g| {
        g.len() == 4
            && g.chars().all(|c| c.is_ascii_digit())
            && g.parse::<u32>()
                .map(|y| (1990..=2100).contains(&y))
                .unwrap_or(false)
    })?;

    let seq = groups
        .iter()
        .skip(year_idx + 1)
        .find(|g| (3..=6).contains(&g.len()) && g.chars().all(|c| c.is_ascii_digit()))?;

    let prefix = groups[..year_idx]
        .iter()
        .rev()
        .find(|g| g.len() <= 6 && g.chars().all(|c| c.is_ascii_alphabetic()))?;

    Some(format!("{}/{}/{}", prefix, groups[year_idx], seq))
}

/// Normalisasi nama supplier untuk pencocokan (bukan untuk ditampilkan).
///
/// Menghapus bentuk badan hukum, tanda baca, dan spasi berlebih:
/// `PT. Sinar Abadi Teknik` → `sinar abadi teknik`.
pub fn normalize_supplier_name(input: &str) -> String {
    let cleaned = clean_text(input).to_lowercase();
    let cleaned: String = cleaned
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();

    let mut tokens: Vec<String> = cleaned
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect();

    // Buang bentuk badan hukum dan kata umum di awal/akhir
    const NOISE: [&str; 20] = [
        "pt", "cv", "ud", "pd", "tbk", "persero", "perum", "koperasi", "yayasan", "firma", "fa",
        "inc", "ltd", "co", "corp", "llc", "gmbh", "the", "dan", "and",
    ];
    while tokens
        .first()
        .map(|t| NOISE.contains(&t.as_str()))
        .unwrap_or(false)
    {
        tokens.remove(0);
    }
    while tokens
        .last()
        .map(|t| NOISE.contains(&t.as_str()))
        .unwrap_or(false)
    {
        tokens.pop();
    }

    // Gabungkan singkatan bertitik yang sudah terpecah: "c v" -> "cv" sudah ditangani di atas;
    // sisa token digabung spasi tunggal
    tokens.join(" ")
}

/// Apakah dua nama supplier kemungkinan besar sama (heuristik token, tanpa fuzzy match).
///
/// Dipakai sebagai filter cepat sebelum perhitungan jarak edit yang lebih mahal.
pub fn supplier_names_compatible(a: &str, b: &str) -> bool {
    let na = normalize_supplier_name(a);
    let nb = normalize_supplier_name(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let ta: Vec<&str> = na.split_whitespace().collect();
    let tb: Vec<&str> = nb.split_whitespace().collect();
    let shared = ta.iter().filter(|t| tb.contains(t)).count();
    // Kedua sisi sudah dipastikan tidak kosong, jadi minimal satu token per sisi; itu
    // membuat `.min()` dan perkalian di bawah aman.
    debug_assert!(!ta.is_empty() && !tb.is_empty());
    // "≥ 60% token sama" ditulis sebagai `shared ≥ 3/5 · min_len`. Perbandingan perkalian
    // dipakai (bukan `shared * 100 / min_len`) karena bentuk itu bisa overflow `usize` dan
    // memblokir build; pembulatan integer pada bentuk bagi juga membuat 3/5 ≠ 60% persis.
    shared * 5 >= ta.len().min(tb.len()) * 3
}

/// Tabel alias satuan → bentuk baku.
const UNIT_ALIASES: [(&str, &str); 32] = [
    ("pcs", "pcs"),
    ("pc", "pcs"),
    ("piece", "pcs"),
    ("pieces", "pcs"),
    ("buah", "pcs"),
    ("unit", "unit"),
    ("units", "unit"),
    ("set", "set"),
    ("sets", "set"),
    ("m", "meter"),
    ("mtr", "meter"),
    ("meter", "meter"),
    ("metre", "meter"),
    ("roll", "roll"),
    ("rol", "roll"),
    ("kg", "kg"),
    ("kgs", "kg"),
    ("kilogram", "kg"),
    ("ltr", "liter"),
    ("liter", "liter"),
    ("litre", "liter"),
    ("l", "liter"),
    ("box", "box"),
    ("dus", "box"),
    ("karton", "box"),
    ("pak", "pack"),
    ("pack", "pack"),
    ("lusin", "lusin"),
    ("jrg", "jerigen"),
    ("jerigen", "jerigen"),
    ("rim", "rim"),
    ("lembar", "lembar"),
];

/// Normalisasi satuan: `mtr` → `meter`, `Pcs` → `pcs`.
pub fn normalize_unit(input: &str) -> Option<String> {
    // Tanda baca dibuang semua: "Pcs.", "mtr)", "(unit)" -> "pcs", "mtr", "unit".
    // Tanpa ini, "Pcs." gagal dikenali dan lolos sebagai satuan mentah sehingga
    // validasi/evaluasi melihat satuan yang berbeda untuk barang yang sama.
    let cleaned: String = clean_text(input)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    for (alias, canonical) in UNIT_ALIASES {
        if cleaned == alias {
            return Some(canonical.to_string());
        }
    }
    // tidak dikenal: kembalikan versi lowercase yang sudah dibersihkan
    Some(cleaned)
}

/// Pisahkan qty yang menempel dengan satuan: `"100 meter"` → `(Some(100.0), Some("meter"))`.
///
/// Hanya bagian **awal** string yang dibaca sebagai angka. Angka di tengah deskripsi
/// (mis. "Baut M8") sengaja tidak dianggap qty agar tidak mengarang kuantitas.
pub fn split_qty_unit(input: &str) -> (Option<f64>, Option<String>) {
    let cleaned = clean_text(input);
    if cleaned.is_empty() {
        return (None, None);
    }

    let mut num_end = 0usize;
    for (idx, ch) in cleaned.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',' | ' ') {
            num_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    // Angka di awal: jalur cepat dan paling umum ("100 meter").
    if num_end > 0 {
        let (num_part, unit_part) = cleaned.split_at(num_end);
        let qty = crate::money::parse_qty(num_part);
        if qty.is_some() {
            return (qty, normalize_unit(unit_part));
        }
    }

    // Pola "<angka> <satuan>" yang **tidak** di awal: "Kabel NYM 100 meter".
    // Hanya satuan yang dikenali tabel alias yang diterima, sehingga "Baut M8" (angka
    // tanpa satuan) dan "Semen 50 kg zak" tetap tidak dikarang qty-nya secara sembarangan.
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    for i in 0..tokens.len() {
        let Some(q) = crate::money::parse_qty(tokens[i]) else {
            continue;
        };
        if let Some(u) = tokens.get(i + 1).and_then(|t| unit_alias(t)) {
            return (Some(q), Some(u));
        }
    }

    (None, None)
}

/// Satuan baku bila token dikenal tabel alias (tanpa menerima satuan bebas).
fn unit_alias(token: &str) -> Option<String> {
    let cleaned: String = clean_text(token)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    UNIT_ALIASES
        .iter()
        .find(|(alias, _)| *alias == cleaned)
        .map(|(_, canonical)| (*canonical).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_menghapus_artifact() {
        assert_eq!(clean_text("PT  Sinar   Abadi"), "PT Sinar Abadi");
        assert_eq!(clean_text("Kabel \u{201C}NYM\u{201D}"), "Kabel \"NYM\"");
        assert_eq!(clean_text("  a\u{00A0}b  "), "a b");
    }

    #[test]
    fn po_number_pola_lengkap() {
        assert_eq!(
            normalize_po_number("PO/2026/00123").as_deref(),
            Some("PO/2026/00123")
        );
        assert_eq!(
            normalize_po_number("po 2026 00123").as_deref(),
            Some("PO/2026/00123")
        );
        assert_eq!(
            normalize_po_number("PO-2026-123").as_deref(),
            Some("PO/2026/123")
        );
        assert_eq!(
            normalize_po_number("No. PO: PO/2026/00123").as_deref(),
            Some("PO/2026/00123")
        );
    }

    #[test]
    fn po_number_prefix_berbeda() {
        assert_eq!(
            normalize_po_number("PRC/2025/00987").as_deref(),
            Some("PRC/2025/00987")
        );
        assert_eq!(
            normalize_po_number("INV 2026 0012").as_deref(),
            Some("INV/2026/0012")
        );
    }

    #[test]
    fn po_number_tanpa_digit_ditolak() {
        assert_eq!(normalize_po_number("No. PO"), None);
        assert_eq!(normalize_po_number(""), None);
    }

    #[test]
    fn po_number_tidak_dipaksa_ke_pola_asing() {
        // nomor format bebas tetap disimpan, tidak dikarang
        assert_eq!(
            normalize_po_number("2026.11.001").as_deref(),
            Some("2026/11/001")
        );
        assert_eq!(normalize_po_number("A-17").as_deref(), Some("A/17"));
    }

    #[test]
    fn supplier_name_menghapus_badan_hukum() {
        assert_eq!(
            normalize_supplier_name("PT. Sinar Abadi Teknik"),
            "sinar abadi teknik"
        );
        assert_eq!(
            normalize_supplier_name("CV Mitra Listrik Nusantara"),
            "mitra listrik nusantara"
        );
        assert_eq!(
            normalize_supplier_name("PT Sinar Abadi Teknik Tbk"),
            "sinar abadi teknik"
        );
    }

    #[test]
    fn supplier_name_konsisten_dengan_variasi() {
        let a = normalize_supplier_name("PT. SINAR ABADI TEKNIK");
        let b = normalize_supplier_name("Sinar  Abadi Teknik");
        assert_eq!(a, b);
    }

    #[test]
    fn supplier_compatible_cepat() {
        assert!(supplier_names_compatible(
            "PT Sinar Abadi Teknik",
            "Sinar Abadi Teknik"
        ));
        assert!(!supplier_names_compatible(
            "PT Sinar Abadi Teknik",
            "CV Mitra Listrik"
        ));
        assert!(!supplier_names_compatible("", "PT Apa Saja"));
    }

    #[test]
    fn unit_alias() {
        assert_eq!(normalize_unit("Mtr").as_deref(), Some("meter"));
        assert_eq!(normalize_unit("Pcs.").as_deref(), Some("pcs"));
        assert_eq!(normalize_unit("dus").as_deref(), Some("box"));
        assert_eq!(normalize_unit("").as_deref(), None);
        // satuan asing dipertahankan apa adanya (lowercase)
        assert_eq!(normalize_unit("Batang").as_deref(), Some("batang"));
    }

    #[test]
    fn split_qty_dan_unit() {
        assert_eq!(
            split_qty_unit("100 meter"),
            (Some(100.0), Some("meter".to_string()))
        );
        assert_eq!(
            split_qty_unit("12pcs"),
            (Some(12.0), Some("pcs".to_string()))
        );
        assert_eq!(
            split_qty_unit("2,5 kg"),
            (Some(2.5), Some("kg".to_string()))
        );
        assert_eq!(split_qty_unit("abc"), (None, None));
    }
}
