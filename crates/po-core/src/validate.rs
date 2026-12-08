//! Aturan validasi V1–V8.
//!
//! Ini adalah **gerbang** antara LLM dan database. Tidak ada hasil ekstraksi yang boleh
//! disimpan sebagai `approved` tanpa melewati fungsi ini.
//!
//! Setiap temuan punya kode (`V1`..`V8`) yang dipakai di tiga tempat sekaligus:
//! penyimpanan (`extraction_fields.validation_flags`), tampilan antarmuka, dan tabel
//! analisis error di BAB 5 — sehingga dosen penguji dapat menelusuri satu temuan
//! dari layar sampai ke laporan evaluasi.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::date::is_plausible_po_date;
use crate::money::Rupiah;
use crate::schema::NormalizedPo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Menggagalkan penyimpanan otomatis: wajib dikoreksi manusia.
    Critical,
    /// Perlu dicek tetapi tidak memblokir: tampil kuning di antarmuka.
    Warning,
}

impl Severity {
    pub fn is_critical(self) -> bool {
        matches!(self, Severity::Critical)
    }

    /// Tingkat yang lebih berat di antara dua temuan.
    ///
    /// Dipakai saat satu jalur field punya beberapa temuan (mis. `items[2]` kena V4 sebagai
    /// peringatan dan V5 sebagai kritis): yang menentukan skor adalah yang **terburuk**,
    /// bukan yang terakhir diperiksa.
    pub fn worst(self, other: Self) -> Self {
        if other.is_critical() || self.is_critical() {
            Severity::Critical
        } else {
            Severity::Warning
        }
    }

    /// Urutan keparahan untuk pengurutan laporan: kritis lebih dulu.
    pub fn rank(self) -> u8 {
        match self {
            Severity::Critical => 2,
            Severity::Warning => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Kode aturan: `V1`..`V8`.
    pub code: &'static str,
    /// Jalur field yang bermasalah, mis. `total_amount` atau `items[2].unit_price`.
    pub field: String,
    pub severity: Severity,
    pub message: String,
}

impl Finding {
    fn critical(code: &'static str, field: impl Into<String>, message: impl Into<String>) -> Self {
        Finding {
            code,
            field: field.into(),
            severity: Severity::Critical,
            message: message.into(),
        }
    }

    fn warning(code: &'static str, field: impl Into<String>, message: impl Into<String>) -> Self {
        Finding {
            code,
            field: field.into(),
            severity: Severity::Warning,
            message: message.into(),
        }
    }
}

/// Konteks eksternal yang dibutuhkan validator (tidak tersedia di `NormalizedPo`).
#[derive(Debug, Clone)]
pub struct ValidationContext {
    /// Tanggal hari ini pada zona waktu pengguna (WIB), dipakai aturan V2.
    pub today: NaiveDate,
    /// Nomor PO yang sudah ada di database. Bila `Some(nomor)` diisi dan sama dengan
    /// dokumen ini, aturan V8 menghasilkan temuan kritis.
    pub existing_po_number: Option<String>,
}

impl ValidationContext {
    pub fn new(today: NaiveDate) -> Self {
        ValidationContext {
            today,
            existing_po_number: None,
        }
    }

    pub fn with_existing_po_number(mut self, po_number: Option<String>) -> Self {
        self.existing_po_number = po_number;
        self
    }
}

/// Apakah nomor PO sesuai pola baku `PREFIX/YYYY/NNNN`?
fn po_number_looks_canonical(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() < 2 {
        return false;
    }
    let has_year = parts
        .iter()
        .any(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()));
    let has_seq = parts
        .iter()
        .any(|p| (3..=6).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()));
    has_year && has_seq
}

/// Jalankan seluruh aturan. Mengembalikan daftar temuan (kosong = semua lolos).
///
/// Fungsi murni: tidak mengakses DB, jam, atau jaringan — `today` dan nomor PO yang sudah
/// ada diberikan oleh pemanggil. Ini membuat pengujian deterministik.
pub fn validate(po: &NormalizedPo, ctx: &ValidationContext) -> Vec<Finding> {
    let mut findings = Vec::new();

    // ---------------- V1: nomor PO wajib ada & berpola ----------------
    match &po.po_number {
        None => findings.push(Finding::critical(
            "V1",
            "po_number",
            "Nomor PO tidak terdeteksi. Dokumen tidak dapat disimpan otomatis.",
        )),
        Some(num) if !po_number_looks_canonical(num) => findings.push(Finding::warning(
            "V1",
            "po_number",
            format!("Nomor PO '{num}' tidak mengikuti pola baku PREFIX/TAHUN/URUTAN."),
        )),
        Some(_) => {}
    }

    // ---------------- V2: tanggal PO masuk akal ----------------
    match po.po_date {
        None => findings.push(Finding::warning(
            "V2",
            "po_date",
            "Tanggal PO tidak terdeteksi.",
        )),
        Some(d) if !is_plausible_po_date(d, ctx.today, 1) => findings.push(Finding::warning(
            "V2",
            "po_date",
            format!(
                "Tanggal PO {d} tidak wajar (masa depan > 1 hari atau lebih dari 10 tahun lalu)."
            ),
        )),
        Some(_) => {}
    }

    // ---------------- V3: NPWP vendor ----------------
    if let Some(sup) = &po.supplier {
        if sup.npwp.is_none() {
            findings.push(Finding::warning(
                "V3",
                "supplier.npwp",
                "NPWP supplier tidak ada atau tidak valid; pencocokan vendor akan memakai nama.",
            ));
        }
    } else {
        findings.push(Finding::warning(
            "V3",
            "supplier",
            "Data supplier tidak terdeteksi.",
        ));
    }

    // ---------------- V4: aritmatika per baris ----------------
    for (idx, item) in po.items.iter().enumerate() {
        let field = format!("items[{idx}]");
        if item.qty.map(|q| q <= 0.0).unwrap_or(true) {
            findings.push(Finding::warning(
                "V4",
                format!("{field}.qty"),
                "Kuantitas tidak ada atau ≤ 0.",
            ));
        }
        if item.unit_price.is_none() {
            findings.push(Finding::warning(
                "V4",
                format!("{field}.unit_price"),
                "Harga satuan tidak terdeteksi.",
            ));
        }
        if let Some(err) = item.arithmetic_error() {
            if !err.same_value(Rupiah::ZERO, 1) {
                findings.push(Finding::warning(
                    "V4",
                    format!("{field}.line_total"),
                    format!(
                        "Jumlah baris {} tidak sama dengan qty × harga satuan (selisih {}).",
                        item.line_total.unwrap_or_default(),
                        err
                    ),
                ));
            }
        }
    }
    if po.items.is_empty() {
        findings.push(Finding::critical(
            "V4",
            "items",
            "Tidak ada item yang terbaca pada tabel PO.",
        ));
    }

    // ---------------- V5: subtotal = jumlah item ----------------
    if let Some(subtotal) = po.subtotal {
        let sum = po.items_sum();
        let tol = std::cmp::max(subtotal.tolerance(), 1);
        if !sum.same_value(subtotal, tol) {
            findings.push(Finding::critical(
                "V5",
                "subtotal",
                format!("Subtotal tertulis {subtotal} ≠ jumlah item {sum} (selisih lebih dari {tol} rupiah)."),
            ));
        }
    } else if !po.items.is_empty() {
        findings.push(Finding::warning(
            "V5",
            "subtotal",
            "Subtotal tidak terdeteksi; nilai akan dihitung dari jumlah item setelah koreksi.",
        ));
    }

    // ---------------- V6: pajak konsisten dengan tarif ----------------
    if let (Some(rate), Some(tax)) = (po.tax_rate, po.tax_amount) {
        if !(0.0..=0.25).contains(&rate) {
            findings.push(Finding::warning(
                "V6",
                "tax_rate",
                format!("Tarif pajak {rate} tidak wajar (0–25%)."),
            ));
        } else {
            let base = po.subtotal_or_zero().as_i64();
            if base > 0 {
                // Dua konvensi sah di Indonesia (PMK 131/2024):
                //   (a) efektif: 11% × harga jual
                //   (b) nominal 12% × DPP nilai lain (11/12 × harga jual)
                let effective = (rate * base as f64).round() as i64;
                // (b) nominal 12% × DPP nilai lain (11/12 × harga jual). Angkanya **11%**
                // dari harga jual — itu inti PMK 131/2024, bukan `rate + 0.01`: memakai
                // tarif tertulis akan menghasilkan 13% saat tarifnya 12% dan menolak
                // pajak yang sebenarnya sah.
                let dpp_lain = ((base as f64) * 11.0 / 12.0 * 0.12).round() as i64;
                let tol = std::cmp::max(1, (base as f64 * 0.005) as i64);
                let ok_a = (tax.as_i64() - effective).abs() <= tol;
                let ok_b = (tax.as_i64() - dpp_lain).abs() <= tol;
                if !ok_a && !ok_b {
                    findings.push(Finding::warning(
                        "V6",
                        "tax_amount",
                        format!(
                            "Pajak tertulis {tax} tidak cocok dengan tarif {:.0}% dari subtotal (perkiraan {effective}).",
                            rate * 100.0
                        ),
                    ));
                }
            }
        }
    }

    // ---------------- V7: total = subtotal + pajak + ongkir − diskon ----------------
    if let Some(total) = po.total_amount {
        let expected = po.expected_total();
        let tol = std::cmp::max(total.tolerance(), 1);
        if !total.same_value(expected, tol) {
            findings.push(Finding::critical(
                "V7",
                "total_amount",
                format!(
                    "Total tertulis {total} ≠ perhitungan {expected} (subtotal + pajak + ongkir − diskon)."
                ),
            ));
        }
    } else {
        findings.push(Finding::critical(
            "V7",
            "total_amount",
            "Total pembayaran tidak terdeteksi.",
        ));
    }

    // ---------------- V8: duplikat nomor PO ----------------
    if let (Some(num), Some(existing)) = (&po.po_number, &ctx.existing_po_number) {
        if num == existing {
            findings.push(Finding::critical(
                "V8",
                "po_number",
                format!("Nomor PO {num} sudah ada di database."),
            ));
        }
    }

    findings
}

/// Ringkasan untuk antarmuka & laporan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ValidationSummary {
    pub total: usize,
    pub critical: usize,
    pub warnings: usize,
    pub codes: Vec<String>,
}

impl ValidationSummary {
    pub fn from_findings(findings: &[Finding]) -> Self {
        let critical = findings.iter().filter(|f| f.severity.is_critical()).count();
        let mut codes: Vec<String> = findings.iter().map(|f| f.code.to_string()).collect();
        codes.sort_unstable();
        codes.dedup();
        ValidationSummary {
            total: findings.len(),
            critical,
            warnings: findings.len() - critical,
            codes,
        }
    }

    pub fn is_blocking(&self) -> bool {
        self.critical > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{NormalizedItem, NormalizedSupplier};

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn ctx() -> ValidationContext {
        ValidationContext::new(date(2026, 12, 2))
    }

    /// PO valid dengan aritmatika konsisten: 2.270.000 + 249.700 = 2.519.700
    fn po_valid() -> NormalizedPo {
        NormalizedPo {
            po_number: Some("PO/2026/00123".into()),
            po_date: Some(date(2026, 11, 20)),
            supplier: Some(NormalizedSupplier {
                name: "PT Sinar Abadi Teknik".into(),
                name_norm: "sinar abadi teknik".into(),
                npwp: Some("01.234.567.8-012.000".into()),
                ..Default::default()
            }),
            items: vec![
                NormalizedItem {
                    line_no: 1,
                    description: "Kabel NYM 2x1.5 mm".into(),
                    qty: Some(100.0),
                    unit: Some("meter".into()),
                    unit_price: Some(Rupiah(12_500)),
                    line_total: Some(Rupiah(1_250_000)),
                },
                NormalizedItem {
                    line_no: 2,
                    description: "MCB 10A Schneider".into(),
                    qty: Some(12.0),
                    unit: Some("pcs".into()),
                    unit_price: Some(Rupiah(85_000)),
                    line_total: Some(Rupiah(1_020_000)),
                },
            ],
            subtotal: Some(Rupiah(2_270_000)),
            tax_rate: Some(0.11),
            tax_amount: Some(Rupiah(249_700)),
            shipping: Some(Rupiah::ZERO),
            discount: Some(Rupiah::ZERO),
            total_amount: Some(Rupiah(2_519_700)),
            currency: "IDR".into(),
            ..Default::default()
        }
    }

    #[test]
    fn po_valid_tidak_menghasilkan_temuan() {
        let findings = validate(&po_valid(), &ctx());
        assert!(
            findings.is_empty(),
            "PO valid seharusnya lolos, tetapi ada: {findings:#?}"
        );
    }

    #[test]
    fn v1_nomor_po_hilang_kritis() {
        let mut po = po_valid();
        po.po_number = None;
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V1" && x.severity.is_critical()));
    }

    #[test]
    fn v1_nomor_po_tidak_baku_hanya_peringatan() {
        let mut po = po_valid();
        po.po_number = Some("A/17".into());
        let f = validate(&po, &ctx());
        let v1: Vec<_> = f.iter().filter(|x| x.code == "V1").collect();
        assert_eq!(v1.len(), 1);
        assert_eq!(v1[0].severity, Severity::Warning);
    }

    #[test]
    fn v2_tanggal_masa_depan_ditolak() {
        let mut po = po_valid();
        po.po_date = Some(date(2027, 6, 1));
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V2"));
    }

    #[test]
    fn v2_tanggal_hilang_hanya_peringatan() {
        let mut po = po_valid();
        po.po_date = None;
        let f = validate(&po, &ctx());
        let v2: Vec<_> = f.iter().filter(|x| x.code == "V2").collect();
        assert_eq!(v2[0].severity, Severity::Warning);
    }

    #[test]
    fn v3_npwp_kosong_peringatan() {
        let mut po = po_valid();
        po.supplier.as_mut().unwrap().npwp = None;
        let f = validate(&po, &ctx());
        assert!(f
            .iter()
            .any(|x| x.code == "V3" && !x.severity.is_critical()));
    }

    #[test]
    fn v4_selisih_per_baris_terdeteksi() {
        let mut po = po_valid();
        po.items[1].line_total = Some(Rupiah(1_000_000)); // seharusnya 1.020.000
        let f = validate(&po, &ctx());
        assert!(f
            .iter()
            .any(|x| x.code == "V4" && x.field.contains("line_total")));
    }

    #[test]
    fn v4_tanpa_item_kritis() {
        let mut po = po_valid();
        po.items.clear();
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V4" && x.severity.is_critical()));
    }

    #[test]
    fn v5_subtotal_tidak_cocok_kritis() {
        let mut po = po_valid();
        po.subtotal = Some(Rupiah(2_500_000));
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V5" && x.severity.is_critical()));
    }

    #[test]
    fn v5_selisih_satu_rupiah_tidak_dianggap_salah() {
        let mut po = po_valid();
        po.subtotal = Some(Rupiah(2_270_001));
        let f = validate(&po, &ctx());
        assert!(!f.iter().any(|x| x.code == "V5"));
    }

    #[test]
    fn v6_pajak_tidak_konsisten_peringatan() {
        let mut po = po_valid();
        po.tax_amount = Some(Rupiah(500_000));
        let f = validate(&po, &ctx());
        assert!(f
            .iter()
            .any(|x| x.code == "V6" && !x.severity.is_critical()));
    }

    #[test]
    fn v6_konvensi_ppn_12_persen_dpp_nilai_lain_diterima() {
        // PMK 131/2024: 12% × (11/12 × 1.000.000) = 110.000
        let mut po = po_valid();
        po.subtotal = Some(Rupiah(1_000_000));
        po.items = vec![NormalizedItem {
            line_no: 1,
            description: "Barang".into(),
            qty: Some(1.0),
            unit_price: Some(Rupiah(1_000_000)),
            line_total: Some(Rupiah(1_000_000)),
            ..Default::default()
        }];
        po.tax_rate = Some(0.12);
        po.tax_amount = Some(Rupiah(110_000));
        po.total_amount = Some(Rupiah(1_110_000));
        let f = validate(&po, &ctx());
        assert!(!f.iter().any(|x| x.code == "V6"), "temuan: {f:#?}");
    }

    #[test]
    fn v7_total_meleset_kritis() {
        let mut po = po_valid();
        po.total_amount = Some(Rupiah(2_600_000));
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V7" && x.severity.is_critical()));
    }

    #[test]
    fn v7_total_hilang_kritis() {
        let mut po = po_valid();
        po.total_amount = None;
        let f = validate(&po, &ctx());
        assert!(f.iter().any(|x| x.code == "V7" && x.severity.is_critical()));
    }

    #[test]
    fn v8_duplikat_nomor_po_kritis() {
        let po = po_valid();
        let c = ctx().with_existing_po_number(Some("PO/2026/00123".into()));
        let f = validate(&po, &c);
        assert!(f.iter().any(|x| x.code == "V8" && x.severity.is_critical()));
    }

    #[test]
    fn v8_nomor_berbeda_lolos() {
        let po = po_valid();
        let c = ctx().with_existing_po_number(Some("PO/2026/99999".into()));
        let f = validate(&po, &c);
        assert!(!f.iter().any(|x| x.code == "V8"));
    }

    #[test]
    fn worst_memilih_tingkat_terberat() {
        // Dua temuan pada jalur field yang sama: skor harus memakai yang terburuk,
        // bukan yang terakhir diproses.
        assert_eq!(
            Severity::Warning.worst(Severity::Critical),
            Severity::Critical
        );
        assert_eq!(
            Severity::Critical.worst(Severity::Warning),
            Severity::Critical
        );
        assert_eq!(
            Severity::Warning.worst(Severity::Warning),
            Severity::Warning
        );
        assert!(Severity::Critical.rank() > Severity::Warning.rank());
    }

    #[test]
    fn ringkasan_menghitung_kritis() {
        let mut po = po_valid();
        po.total_amount = Some(Rupiah(1));
        let summary = ValidationSummary::from_findings(&validate(&po, &ctx()));
        assert!(summary.is_blocking());
        assert!(summary.critical >= 1);
        assert!(summary.codes.iter().any(|c| c == "V7"));
        assert_eq!(summary.total, summary.critical + summary.warnings);
    }
}
