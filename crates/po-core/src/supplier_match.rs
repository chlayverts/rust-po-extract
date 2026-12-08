//! Pencocokan hasil ekstraksi ke master data supplier.
//!
//! Urutan prioritas (kuat → lemah):
//! 1. **NPWP sama** — hampir pasti vendor yang sama.
//! 2. **Nama ternormalisasi sama** — `PT Sinar Abadi` == `Sinar Abadi Teknik`? tidak,
//!    tetapi `PT. Sinar Abadi` == `Sinar Abadi` ya.
//! 3. **Kemiripan ≥ 0,85** — pakai jarak Levenshtein ternormalisasi (trigram terlalu mahal
//!    untuk data kecil dan sulit dijelaskan saat sidang).
//! 4. **0,70–0,85** — disarankan sebagai kandidat, **tidak** dipilih otomatis.
//! 5. **< 0,70** — dianggap vendor baru (`unverified`).
//!
//! Aturan penting: dua supplier **tidak boleh** digabung otomatis tanpa konfirmasi manusia,
//! karena kesalahan penggabungan akan mencampur data keuangan dua vendor.

use serde::{Deserialize, Serialize};

use crate::normalize::normalize_supplier_name;

/// Kandidat supplier di master data (subset kolom yang dibutuhkan pencocokan).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupplierCandidate {
    pub id: i64,
    pub name: String,
    pub name_norm: String,
    pub npwp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MatchOutcome {
    /// Cocok kuat: aman dipakai otomatis (NPWP sama, atau nama identik).
    Exact {
        supplier_id: i64,
        score: f64,
        by: MatchBasis,
    },
    /// Perlu konfirmasi operator sebelum dipakai.
    Suggested {
        supplier_id: i64,
        score: f64,
        name: String,
    },
    /// Tidak ada yang cukup mirip → buat supplier baru.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchBasis {
    Npwp,
    NameIdentical,
    NameFuzzy,
}

impl MatchOutcome {
    pub fn supplier_id(&self) -> Option<i64> {
        match self {
            MatchOutcome::Exact { supplier_id, .. } => Some(*supplier_id),
            MatchOutcome::Suggested { supplier_id, .. } => Some(*supplier_id),
            MatchOutcome::None => None,
        }
    }

    pub fn is_auto(&self) -> bool {
        matches!(self, MatchOutcome::Exact { .. })
    }
}

/// Jarak Levenshtein dengan dua baris memori (O(min(n,m))).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = std::cmp::min(std::cmp::min(cur[j] + 1, prev[j + 1] + 1), prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Kemiripan berbasis token (0.0–1.0): irisan himpunan kata dibagi gabungannya.
///
/// Diperlukan karena Levenshtein menghukum panjang: `"sinar abadi"` vs
/// `"sinar abadi teknik"` hanya 0,61 (di bawah ambang saran 0,70), padahal jelas vendor
/// yang sama dengan nama dipersingkat. Levenshtein tetap dipakai untuk salah ketik
/// (`tekns` vs `teknik`), aturan ini untuk nama yang sebagian kata-nya hilang.
pub fn token_similarity(a: &str, b: &str) -> f64 {
    let ta: Vec<&str> = a.split_whitespace().collect();
    let tb: Vec<&str> = b.split_whitespace().collect();
    if ta.is_empty() && tb.is_empty() {
        return 0.0;
    }
    let irisan = ta.iter().filter(|t| tb.contains(t)).count();
    // Koefisien Dice: `2·|A∩B| / (|A|+|B|)`. Dipilih (bukan Jaccard) karena Jaccard
    // menghukum nama yang dipersingkat terlalu keras: "sinar abadi" vs "sinar abadi teknik"
    // hanya 0,67 — tepat di bawah ambang saran — sehingga tidak muncul sebagai kandidat.
    // Dice memberi 0,80: masuk rentang "disarankan", tetap tidak otomatis dipilih.
    let total = ta.len() + tb.len();
    if total == 0 {
        0.0
    } else {
        (2 * irisan) as f64 / total as f64
    }
}

/// Kemiripan 0.0–1.0 berdasarkan Levenshtein ternormalisasi.
pub fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let max_len = std::cmp::max(a.chars().count(), b.chars().count());
    if max_len == 0 {
        return 1.0;
    }
    1.0 - (levenshtein(a, b) as f64 / max_len as f64)
}

/// Ambang keputusan pencocokan.
#[derive(Debug, Clone, Copy)]
pub struct MatchConfig {
    pub auto: f64,
    pub suggest: f64,
}

impl Default for MatchConfig {
    fn default() -> Self {
        MatchConfig {
            auto: 0.85,
            suggest: 0.70,
        }
    }
}

/// Cocokkan satu supplier hasil ekstraksi ke daftar master.
pub fn match_supplier(
    name: Option<&str>,
    npwp: Option<&str>,
    candidates: &[SupplierCandidate],
    cfg: MatchConfig,
) -> MatchOutcome {
    // 1. NPWP adalah kunci terkuat
    if let Some(npwp) = npwp {
        if let Some(c) = candidates.iter().find(|c| c.npwp.as_deref() == Some(npwp)) {
            return MatchOutcome::Exact {
                supplier_id: c.id,
                score: 1.0,
                by: MatchBasis::Npwp,
            };
        }
    }

    let name = match name {
        Some(n) if !n.trim().is_empty() => n,
        _ => return MatchOutcome::None,
    };
    let target = normalize_supplier_name(name);
    if target.is_empty() {
        return MatchOutcome::None;
    }

    // 2. Nama ternormalisasi identik
    if let Some(c) = candidates.iter().find(|c| c.name_norm == target) {
        return MatchOutcome::Exact {
            supplier_id: c.id,
            score: 1.0,
            by: MatchBasis::NameIdentical,
        };
    }

    // 3. Kemiripan tertinggi — gabungan dua ukuran, bukan salah satunya:
    //    Levenshtein untuk salah ketik OCR, token untuk nama yang dipersingkat.
    let mut best: Option<(f64, &SupplierCandidate)> = None;
    for c in candidates {
        let s = similarity(&target, &c.name_norm).max(token_similarity(&target, &c.name_norm));
        if best.map(|(bs, _)| s > bs).unwrap_or(true) {
            best = Some((s, c));
        }
    }

    match best {
        Some((score, c)) if score >= cfg.auto => MatchOutcome::Exact {
            supplier_id: c.id,
            score,
            by: MatchBasis::NameFuzzy,
        },
        Some((score, c)) if score >= cfg.suggest => MatchOutcome::Suggested {
            supplier_id: c.id,
            score,
            name: c.name.clone(),
        },
        _ => MatchOutcome::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates() -> Vec<SupplierCandidate> {
        vec![
            SupplierCandidate {
                id: 1,
                name: "PT Sinar Abadi Teknik".into(),
                name_norm: "sinar abadi teknik".into(),
                npwp: Some("01.234.567.8-012.000".into()),
            },
            SupplierCandidate {
                id: 2,
                name: "CV Mitra Listrik Nusantara".into(),
                name_norm: "mitra listrik nusantara".into(),
                npwp: Some("02.345.678.9-013.000".into()),
            },
        ]
    }

    #[test]
    fn levenshtein_dasar() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", ""), 3);
        assert_eq!(levenshtein("sama", "sama"), 0);
        // karakter non-ASCII tidak panic
        assert_eq!(levenshtein("café", "cafe"), 1);
    }

    #[test]
    fn similarity_token_untuk_nama_dipersingkat() {
        // Levenshtein menghukum panjang; token tidak. Keduanya harus > 0 dan masuk akal.
        // Dice: 2·2/(2+3) = 0,8 → rentang "disarankan" (0,70–0,85), bukan otomatis.
        assert!((token_similarity("sinar abadi", "sinar abadi teknik") - 0.8).abs() < 1e-9);
        assert_eq!(token_similarity("sinar abadi", "sinar abadi"), 1.0);
        assert_eq!(token_similarity("abc", "xyz"), 0.0);
        assert_eq!(token_similarity("", ""), 0.0);
        assert!(similarity("sinar abadi", "sinar abadi teknik") < 0.70);
    }

    #[test]
    fn similarity_rentang() {
        assert_eq!(similarity("abc", "abc"), 1.0);
        assert_eq!(similarity("abc", "xyz"), 0.0);
        assert!((0.0..=1.0).contains(&similarity("sinar abadi", "sinar abdi")));
    }

    #[test]
    fn cocok_lewat_npwp_lebih_kuat_dari_nama() {
        let out = match_supplier(
            Some("Nama Yang Salah Sekali"),
            Some("01.234.567.8-012.000"),
            &candidates(),
            MatchConfig::default(),
        );
        match out {
            MatchOutcome::Exact {
                supplier_id, by, ..
            } => {
                assert_eq!(supplier_id, 1);
                assert_eq!(by, MatchBasis::Npwp);
            }
            other => panic!("harus Exact via NPWP, dapat: {other:?}"),
        }
    }

    #[test]
    fn cocok_lewat_nama_identik_setelah_normalisasi() {
        let out = match_supplier(
            Some("PT. SINAR ABADI TEKNIK"),
            None,
            &candidates(),
            MatchConfig::default(),
        );
        match out {
            MatchOutcome::Exact {
                supplier_id, by, ..
            } => {
                assert_eq!(supplier_id, 1);
                assert_eq!(by, MatchBasis::NameIdentical);
            }
            other => panic!("harus Exact, dapat: {other:?}"),
        }
    }

    #[test]
    fn typo_ocr_masih_tercocok() {
        // huruf hilang akibat OCR
        let out = match_supplier(
            Some("PT Sinar Abadi Teknk"),
            None,
            &candidates(),
            MatchConfig::default(),
        );
        assert!(out.is_auto(), "dapat: {out:?}");
        assert_eq!(out.supplier_id(), Some(1));
    }

    #[test]
    fn nama_agak_mirip_hanya_disarankan() {
        let out = match_supplier(
            Some("Sinar Abadi"),
            None,
            &candidates(),
            MatchConfig::default(),
        );
        match out {
            MatchOutcome::Suggested { supplier_id, .. } => assert_eq!(supplier_id, 1),
            other => panic!("harus Suggested, dapat: {other:?}"),
        }
    }

    #[test]
    fn vendor_baru_menghasilkan_none() {
        let out = match_supplier(
            Some("PT Cahaya Baru Sejahtera"),
            None,
            &candidates(),
            MatchConfig::default(),
        );
        assert_eq!(out, MatchOutcome::None);
        assert_eq!(out.supplier_id(), None);
        assert!(!out.is_auto());
    }

    #[test]
    fn nama_kosong_atau_master_kosong() {
        assert_eq!(
            match_supplier(None, None, &candidates(), MatchConfig::default()),
            MatchOutcome::None
        );
        assert_eq!(
            match_supplier(Some("  "), None, &candidates(), MatchConfig::default()),
            MatchOutcome::None
        );
        assert_eq!(
            match_supplier(Some("PT Apa Saja"), None, &[], MatchConfig::default()),
            MatchOutcome::None
        );
    }

    #[test]
    fn npwp_salah_tidak_memaksa_cocok() {
        // NPWP tidak ada di master → jatuh ke pencocokan nama, bukan memilih sembarang
        let out = match_supplier(
            Some("PT Tidak Dikenal"),
            Some("99.999.999.9-999.000"),
            &candidates(),
            MatchConfig::default(),
        );
        assert_eq!(out, MatchOutcome::None);
    }
}
