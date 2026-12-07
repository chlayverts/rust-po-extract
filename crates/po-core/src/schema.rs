//! Kontrak data antara LLM dan aplikasi.
//!
//! Ada dua tipe dengan peran berbeda dan **jangan dicampur**:
//!
//! - [`RawExtraction`] — bentuk *apa adanya* dari LLM. Semua nilai berupa `String`/`Option`,
//!   karena LLM mengembalikan teks dan kita tidak boleh mempercayainya sebagai angka.
//! - [`NormalizedPo`] — bentuk siap simpan: `Rupiah`, `NaiveDate`, NPWP terformat.
//!   Hanya bisa dibuat lewat [`RawExtraction::normalize`], sehingga mustahil menyimpan
//!   data yang belum dinormalisasi.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::date::parse_date;
use crate::money::{parse_qty, parse_rupiah, Rupiah};
use crate::normalize::{
    clean_text, normalize_po_number, normalize_supplier_name, normalize_unit, split_qty_unit,
};
use crate::npwp::normalize_npwp;
use crate::priority::Priority;

fn non_empty(s: &Option<String>) -> Option<String> {
    s.as_ref()
        .map(|v| clean_text(v))
        .filter(|v| !v.is_empty() && v.to_lowercase() != "null" && v != "-")
}

// ---------------------------------------------------------------------------
// Deserializer lenient untuk output LLM
//
// LLM tidak konsisten soal tipe: nominal kadang angka, kadang string berformat
// Indonesia ("1.500.000"), kadang float; qty kadang "10" kadang 10.5. Dengan
// deserializer turunan biasa, **satu** field yang salah ketik menggagalkan
// deserialisasi seluruh dokumen — PO yang sebenarnya bisa diekstrak 90% malah
// terbuang semua. Fungsi-fungsi di bawah menerima semua bentuk yang wajar dan
// mengubah yang tidak bisa dipahami menjadi `None` (ditangani validasi V1–V8
// sebagai field hilang), bukan error tingkat dokumen.
// ---------------------------------------------------------------------------

/// Ubah nilai JSON apa pun menjadi `i64` bila masuk akal, selain itu `None`.
fn coerce_i64(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .or_else(|| n.as_f64().map(|f| f.round() as i64)),
        serde_json::Value::String(s) => {
            let t = s.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("null") || t == "-" {
                return None;
            }
            parse_rupiah(t)
                .map(|r| r.as_i64())
                .or_else(|| t.parse::<i64>().ok())
        }
        _ => None,
    }
}

/// Ubah nilai JSON apa pun menjadi `f64` bila masuk akal, selain itu `None`.
fn coerce_f64(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => {
            let t = s.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("null") || t == "-" {
                return None;
            }
            parse_qty(t).or_else(|| t.replace(',', ".").parse::<f64>().ok())
        }
        _ => None,
    }
}

/// Ubah nilai JSON apa pun menjadi `u32` bila masuk akal, selain itu `None`.
fn coerce_u32(v: &serde_json::Value) -> Option<u32> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::Number(n) => n
            .as_u64()
            .and_then(|u| u32::try_from(u).ok())
            .or_else(|| n.as_f64().map(|f| f as u32)),
        serde_json::Value::String(s) => {
            let t = s.trim();
            t.parse::<u32>()
                .ok()
                .or_else(|| t.parse::<f64>().ok().map(|f| f as u32))
        }
        _ => None,
    }
}

fn de_opt_i64<'de, D>(d: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|x| coerce_i64(&x)))
}

fn de_opt_f64<'de, D>(d: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|x| coerce_f64(&x)))
}

fn de_opt_u32<'de, D>(d: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|x| coerce_u32(&x)))
}

/// Daftar item: elemen yang tidak bisa diparse dilewati, bukan menggagalkan
/// seluruh dokumen. Elemen string diperlakukan sebagai deskripsi baris.
fn de_items<'de, D>(d: D) -> Result<Vec<ItemRaw>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(v.into_iter()
        .filter_map(|x| match x {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(ItemRaw {
                description: Some(s),
                ..Default::default()
            }),
            serde_json::Value::Object(_) => serde_json::from_value(x).ok(),
            _ => None,
        })
        .collect())
}

/// Supplier/buyer kadang dikirim LLM sebagai string nama saja, bukan objek.
fn de_opt_supplier<'de, D>(d: D) -> Result<Option<RawSupplier>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|x| match x {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(RawSupplier {
            name: Some(s),
            ..Default::default()
        }),
        serde_json::Value::Object(_) => serde_json::from_value(x).ok(),
        _ => None,
    }))
}

fn de_opt_buyer<'de, D>(d: D) -> Result<Option<BuyerRaw>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|x| match x {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(BuyerRaw {
            name: Some(s),
            ..Default::default()
        }),
        serde_json::Value::Object(_) => serde_json::from_value(x).ok(),
        _ => None,
    }))
}

/// Hasil mentah LLM. Field `Option` + `#[serde(default)]` agar JSON yang tidak lengkap
/// tetap bisa di-deserialize (LLM sering menghilangkan field yang nilainya null).
///
/// Field numerik memakai deserializer lenient (lihat [`coerce_i64`]): satu field
/// yang tipenya tidak sesuai tidak boleh menggagalkan seluruh dokumen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RawExtraction {
    pub po_number: Option<String>,
    pub po_date: Option<String>,
    #[serde(deserialize_with = "de_opt_supplier")]
    pub supplier: Option<RawSupplier>,
    #[serde(deserialize_with = "de_opt_buyer")]
    pub buyer: Option<BuyerRaw>,
    #[serde(deserialize_with = "de_items")]
    pub items: Vec<ItemRaw>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub subtotal: Option<i64>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub tax_rate: Option<f64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub tax_amount: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub shipping: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub discount: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub total_amount: Option<i64>,
    pub currency: Option<String>,
    pub payment_terms: Option<String>,
    pub delivery_date: Option<String>,
    pub notes: Option<String>,
    /// Prioritas yang **dinyatakan LLM** (`"urgent"`/`"normal"`/null).
    ///
    /// Ini bukan keputusan akhir: pipeline membandingkannya dengan label yang benar-benar
    /// terbaca di dokumen (lihat [`crate::priority::decide`]). Null berarti LLM tidak
    /// menyebutnya — bukan berarti dokumen normal.
    pub priority: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RawSupplier {
    pub name: Option<String>,
    pub npwp: Option<String>,
    pub address: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuyerRaw {
    pub name: Option<String>,
    pub npwp: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemRaw {
    #[serde(deserialize_with = "de_opt_u32")]
    pub line_no: Option<u32>,
    pub description: Option<String>,
    #[serde(deserialize_with = "de_opt_f64")]
    pub qty: Option<f64>,
    pub unit: Option<String>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub unit_price: Option<i64>,
    #[serde(deserialize_with = "de_opt_i64")]
    pub line_total: Option<i64>,
}

// ---------------------------------------------------------------------------
// Bentuk ternormalisasi
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NormalizedPo {
    pub po_number: Option<String>,
    pub po_date: Option<NaiveDate>,
    pub supplier: Option<NormalizedSupplier>,
    pub buyer: Option<NormalizedSupplier>,
    pub items: Vec<NormalizedItem>,
    pub subtotal: Option<Rupiah>,
    pub tax_rate: Option<f64>,
    pub tax_amount: Option<Rupiah>,
    pub shipping: Option<Rupiah>,
    pub discount: Option<Rupiah>,
    pub total_amount: Option<Rupiah>,
    pub currency: String,
    pub payment_terms: Option<String>,
    pub delivery_date: Option<NaiveDate>,
    pub notes: Option<String>,
    /// Prioritas menurut hasil ekstraksi. `Normal` bila tidak disebut — pemanggil yang
    /// punya teks dokumen wajib memakai [`crate::priority::decide`] untuk keputusan akhir.
    pub priority: Priority,
    /// Catatan selama normalisasi (mis. "NPWP 14 digit ditolak"). Ditampilkan di UI,
    /// bukan sebagai error — ini jejak transparansi pemrosesan.
    pub warnings: Vec<String>,
}

impl NormalizedPo {
    pub fn subtotal_or_zero(&self) -> Rupiah {
        self.subtotal.unwrap_or(Rupiah::ZERO)
    }
    pub fn tax_or_zero(&self) -> Rupiah {
        self.tax_amount.unwrap_or(Rupiah::ZERO)
    }
    pub fn shipping_or_zero(&self) -> Rupiah {
        self.shipping.unwrap_or(Rupiah::ZERO)
    }
    pub fn discount_or_zero(&self) -> Rupiah {
        self.discount.unwrap_or(Rupiah::ZERO)
    }
    pub fn total_or_zero(&self) -> Rupiah {
        self.total_amount.unwrap_or(Rupiah::ZERO)
    }

    /// Jumlah seluruh line_total item seperti tertulis di dokumen.
    pub fn items_sum(&self) -> Rupiah {
        self.items.iter().map(|i| i.effective_line_total()).sum()
    }

    /// Jumlah qty × unit_price hasil hitung sistem (pembanding untuk validasi V4).
    pub fn recomputed_items_sum(&self) -> Rupiah {
        self.items.iter().map(|i| i.recomputed_line_total()).sum()
    }

    /// Total yang seharusnya menurut aritmatika.
    pub fn expected_total(&self) -> Rupiah {
        self.subtotal_or_zero() + self.tax_or_zero() + self.shipping_or_zero()
            - self.discount_or_zero()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NormalizedSupplier {
    pub name: String,
    /// Kunci pembanding untuk pencocokan master data (bukan untuk ditampilkan).
    pub name_norm: String,
    pub npwp: Option<String>,
    pub address: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NormalizedItem {
    pub line_no: u32,
    pub description: String,
    pub qty: Option<f64>,
    pub unit: Option<String>,
    pub unit_price: Option<Rupiah>,
    pub line_total: Option<Rupiah>,
}

impl NormalizedItem {
    /// Nilai baris yang dipakai untuk menjumlahkan subtotal.
    ///
    /// Urutan prioritas: `line_total` tertulis (dokumen adalah sumber kebenaran),
    /// fallback qty × unit_price bila line_total tidak ada, selain itu 0.
    pub fn effective_line_total(&self) -> Rupiah {
        if let Some(t) = self.line_total {
            return t;
        }
        self.recomputed_line_total()
    }

    /// Hitung qty × unit_price (dibulatkan ke rupiah). `ZERO` bila datanya tidak lengkap.
    pub fn recomputed_line_total(&self) -> Rupiah {
        match (self.qty, self.unit_price) {
            (Some(q), Some(p)) if q > 0.0 => Rupiah((q * p.as_i64() as f64).round() as i64),
            _ => Rupiah::ZERO,
        }
    }

    /// Selisih antara line_total tertulis dan hasil hitung qty × unit_price.
    pub fn arithmetic_error(&self) -> Option<Rupiah> {
        match (self.qty, self.unit_price, self.line_total) {
            (Some(q), Some(p), Some(t)) if q > 0.0 => {
                let computed = (q * p.as_i64() as f64).round() as i64;
                Some(Rupiah(t.as_i64() - computed))
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Normalisasi
// ---------------------------------------------------------------------------

impl RawExtraction {
    /// Ubah hasil mentah LLM menjadi struktur bertipe, sambil mencatat peringatan.
    ///
    /// Tidak pernah gagal: nilai yang tidak bisa dipahami menjadi `None` (null) +
    /// satu entri di `warnings`. Kegagalan tingkat dokumen ditangani oleh validasi.
    pub fn normalize(&self) -> NormalizedPo {
        let mut warnings = Vec::new();

        let po_number = match non_empty(&self.po_number) {
            Some(raw) => {
                let norm = normalize_po_number(&raw);
                if norm.is_none() {
                    warnings.push(format!("Nomor PO tidak dikenali: {raw:?}"));
                }
                norm
            }
            None => None,
        };

        let po_date = match non_empty(&self.po_date) {
            Some(raw) => {
                // `parse_date` mengembalikan `NaiveDate`; `parse_date_iso` mengembalikan
                // `String` (bentuk siap-JSON). Keduanya tidak bisa di-`or_else`-kan —
                // tipe kembalian `po_date` adalah `Option<NaiveDate>`, jadi cukup satu.
                let parsed = parse_date(&raw);
                if parsed.is_none() {
                    warnings.push(format!("Tanggal PO tidak dikenali: {raw:?}"));
                }
                parsed
            }
            None => None,
        };

        let supplier = self.supplier.as_ref().and_then(|s| {
            let name = non_empty(&s.name)?;
            let npwp = match non_empty(&s.npwp) {
                Some(n) => {
                    let r = normalize_npwp(&n);
                    if !r.is_valid() {
                        warnings.push(format!("NPWP supplier tidak valid ({r:?}): {n:?}"));
                    }
                    r.as_storable().map(str::to_string)
                }
                None => None,
            };
            Some(NormalizedSupplier {
                name_norm: normalize_supplier_name(&name),
                name,
                npwp,
                address: non_empty(&s.address),
                email: non_empty(&s.email),
                phone: non_empty(&s.phone),
            })
        });

        let buyer = self.buyer.as_ref().and_then(|b| {
            let name = non_empty(&b.name)?;
            Some(NormalizedSupplier {
                name_norm: normalize_supplier_name(&name),
                name,
                npwp: non_empty(&b.npwp).and_then(|n| {
                    normalize_npwp(&n).as_storable().map(str::to_string)
                }),
                address: None,
                email: None,
                phone: None,
            })
        });

        let items: Vec<NormalizedItem> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let description = non_empty(&item.description)?;
                // Lewati baris yang jelas bukan item (header tabel terbawa OCR)
                let lower = description.to_lowercase();
                if matches!(
                    lower.as_str(),
                    "no" | "no." | "deskripsi" | "description" | "qty" | "jumlah" | "harga"
                ) {
                    return None;
                }

                // qty: LLM kadang mengisi angka, kadang menempelkan satuan pada deskripsi.
                // Satuan hanya diambil bila qty juga berhasil dibaca, agar deskripsi biasa
                // seperti "Baut M8" tidak dianggap sebagai satuan.
                let (qty, unit_from_text) = match item.qty {
                    Some(q) => (Some(q), None),
                    None => {
                        let (q, u) = split_qty_unit(item.description.as_deref().unwrap_or(""));
                        if q.is_some() {
                            (q, u.filter(|u| u.split_whitespace().count() <= 2))
                        } else {
                            (None, None)
                        }
                    }
                };

                let unit = item
                    .unit
                    .as_deref()
                    .and_then(normalize_unit)
                    .or(unit_from_text);

                Some(NormalizedItem {
                    line_no: item.line_no.unwrap_or(idx as u32 + 1),
                    description,
                    qty,
                    unit,
                    unit_price: item.unit_price.map(Rupiah::new),
                    line_total: item.line_total.map(Rupiah::new),
                })
            })
            .collect();

        let subtotal = self.subtotal.map(Rupiah::new);
        let tax_amount = self.tax_amount.map(Rupiah::new);
        let shipping = self.shipping.map(Rupiah::new);
        let discount = self.discount.map(Rupiah::new);
        let total_amount = self.total_amount.map(Rupiah::new);

        let currency = self
            .currency
            .as_deref()
            .map(|c| c.trim().to_uppercase())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "IDR".to_string());

        let priority = match self.priority.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => match Priority::parse(raw) {
                Some(p) => p,
                None => {
                    warnings.push(format!("Prioritas tidak dikenali: {raw:?}"));
                    Priority::Normal
                }
            },
            _ => Priority::Normal,
        };

        NormalizedPo {
            po_number,
            po_date,
            supplier,
            buyer,
            items,
            subtotal,
            tax_rate: self.tax_rate,
            tax_amount,
            shipping,
            discount,
            total_amount,
            currency,
            payment_terms: non_empty(&self.payment_terms),
            delivery_date: non_empty(&self.delivery_date).and_then(|d| parse_date(&d)),
            notes: non_empty(&self.notes),
            priority,
            warnings,
        }
    }
}

/// Parse hasil JSON dari LLM menjadi [`RawExtraction`].
///
/// Toleran terhadap dua hal yang sering terjadi: (a) JSON dibungkus markdown fence,
/// (b) ada teks penjelasan sebelum/sesudah objek JSON.
pub fn parse_llm_json(raw: &str) -> Result<RawExtraction, serde_json::Error> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<RawExtraction>(trimmed) {
        return Ok(v);
    }

    // Buang fence ```json ... ```
    let unfenced = trimmed
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    if let Ok(v) = serde_json::from_str::<RawExtraction>(unfenced) {
        return Ok(v);
    }

    // Ambil substring dari '{' pertama sampai '}' terakhir
    if let (Some(start), Some(end)) = (unfenced.find('{'), unfenced.rfind('}')) {
        if start < end {
            return serde_json::from_str::<RawExtraction>(&unfenced[start..=end]);
        }
    }

    serde_json::from_str::<RawExtraction>(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialize_json_lengkap() {
        let json = r#"{
            "po_number": "PO/2026/00123",
            "po_date": "20 November 2026",
            "supplier": {"name": "PT Sinar Abadi Teknik", "npwp": "012345678012000"},
            "buyer": {"name": "PT Nusantara Jaya", "npwp": null},
            "items": [
                {"line_no": 1, "description": "Kabel NYM 2x1.5 mm", "qty": 100,
                 "unit": "meter", "unit_price": 12500, "line_total": 1250000}
            ],
            "subtotal": 1250000, "tax_rate": 0.11, "tax_amount": 137500,
            "shipping": 0, "discount": 0, "total_amount": 1387500,
            "currency": "IDR", "payment_terms": "30 hari", "delivery_date": null, "notes": null
        }"#;
        let raw: RawExtraction = serde_json::from_str(json).unwrap();
        assert_eq!(raw.items.len(), 1);
        assert_eq!(raw.subtotal, Some(1_250_000));
    }

    #[test]
    fn deserialize_json_tidak_lengkap_tetap_berhasil() {
        let raw: RawExtraction = serde_json::from_str(r#"{"po_number": "PO/2026/1"}"#).unwrap();
        assert_eq!(raw.po_number.as_deref(), Some("PO/2026/1"));
        assert!(raw.items.is_empty());
        assert_eq!(raw.subtotal, None);
    }

    #[test]
    fn normalisasi_lengkap() {
        let raw = RawExtraction {
            po_number: Some("po 2026 00123".into()),
            po_date: Some("20 November 2026".into()),
            supplier: Some(RawSupplier {
                name: Some("PT. Sinar Abadi Teknik".into()),
                npwp: Some("012345678012000".into()),
                ..Default::default()
            }),
            items: vec![ItemRaw {
                line_no: Some(1),
                description: Some("Kabel NYM".into()),
                qty: Some(100.0),
                unit: Some("mtr".into()),
                unit_price: Some(12_500),
                line_total: Some(1_250_000),
            }],
            subtotal: Some(1_250_000),
            tax_rate: Some(0.11),
            tax_amount: Some(137_500),
            total_amount: Some(1_387_500),
            ..Default::default()
        };

        let po = raw.normalize();
        assert_eq!(po.po_number.as_deref(), Some("PO/2026/00123"));
        assert_eq!(po.po_date.unwrap().to_string(), "2026-11-20");
        let s = po.supplier.unwrap();
        assert_eq!(s.name_norm, "sinar abadi teknik");
        assert_eq!(s.npwp.as_deref(), Some("01.234.567.8-012.000"));
        assert_eq!(po.items[0].unit.as_deref(), Some("meter"));
        assert_eq!(po.items[0].line_total, Some(Rupiah(1_250_000)));
        assert!(po.warnings.is_empty());
    }

    #[test]
    fn normalisasi_mencatat_peringatan_bukan_gagal() {
        let raw = RawExtraction {
            po_number: Some("No. PO".into()),
            po_date: Some("kemarin".into()),
            supplier: Some(RawSupplier {
                name: Some("PT A".into()),
                npwp: Some("01234567801200".into()), // 14 digit
                ..Default::default()
            }),
            ..Default::default()
        };
        let po = raw.normalize();
        assert_eq!(po.po_number, None);
        assert_eq!(po.po_date, None);
        assert_eq!(po.supplier.unwrap().npwp, None);
        assert_eq!(po.warnings.len(), 3);
    }

    #[test]
    fn baris_header_tabel_dibuang() {
        let raw = RawExtraction {
            items: vec![
                ItemRaw {
                    description: Some("Deskripsi".into()),
                    ..Default::default()
                },
                ItemRaw {
                    description: Some("Kabel NYM".into()),
                    qty: Some(10.0),
                    unit_price: Some(1000),
                    line_total: Some(10_000),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let po = raw.normalize();
        assert_eq!(po.items.len(), 1);
        assert_eq!(po.items[0].description, "Kabel NYM");
    }

    #[test]
    fn item_tanpa_deskripsi_dibuang() {
        let raw = RawExtraction {
            items: vec![ItemRaw {
                qty: Some(5.0),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(raw.normalize().items.is_empty());
    }

    #[test]
    fn deskripsi_tanpa_angka_qty_tetap_none() {
        let raw = RawExtraction {
            items: vec![ItemRaw {
                description: Some("Baut M8".into()),
                qty: None,
                unit: None,
                unit_price: Some(500),
                line_total: Some(5000),
                ..Default::default()
            }],
            ..Default::default()
        };
        // deskripsi tanpa angka: qty tetap None, tidak dikarang
        let po = raw.normalize();
        assert_eq!(po.items[0].qty, None);
        assert_eq!(po.items[0].unit, None);
    }

    #[test]
    fn qty_dan_satuan_dari_deskripsi_dipisah() {
        let raw = RawExtraction {
            items: vec![ItemRaw {
                description: Some("Kabel NYM 100 meter".into()),
                qty: None,
                unit: None,
                unit_price: Some(12_500),
                line_total: Some(1_250_000),
                ..Default::default()
            }],
            ..Default::default()
        };
        let po = raw.normalize();
        assert_eq!(po.items[0].qty, Some(100.0));
        assert_eq!(po.items[0].unit.as_deref(), Some("meter"));
    }

    #[test]
    fn prioritas_urgent_dibaca_dari_json_llm() {
        let raw: RawExtraction =
            serde_json::from_str(r#"{"po_number": "PO/2026/1", "priority": "urgent"}"#).unwrap();
        assert_eq!(raw.normalize().priority, Priority::Urgent);
    }

    #[test]
    fn prioritas_tidak_disebut_berarti_normal_tanpa_peringatan() {
        // Field ini opsional: JSON lama (sebelum fitur prioritas) harus tetap sah, dan
        // ketiadaan label tidak boleh menghasilkan peringatan — kalau tidak, setiap
        // dokumen normal akan tampak bermasalah di halaman tinjauan.
        let raw: RawExtraction = serde_json::from_str(r#"{"po_number": "PO/2026/1"}"#).unwrap();
        let po = raw.normalize();
        assert_eq!(po.priority, Priority::Normal);
        assert!(po.warnings.is_empty());
    }

    #[test]
    fn prioritas_tak_dikenal_jadi_peringatan_bukan_tebakan() {
        let raw: RawExtraction =
            serde_json::from_str(r#"{"priority": "sangat penting sekali"}"#).unwrap();
        let po = raw.normalize();
        assert_eq!(po.priority, Priority::Normal);
        assert_eq!(po.warnings.len(), 1);
        assert!(po.warnings[0].contains("Prioritas"));
    }

    #[test]
    fn parse_llm_json_membersihkan_fence() {
        let raw = "```json\n{\"po_number\": \"PO/2026/1\"}\n```";
        let parsed = parse_llm_json(raw).unwrap();
        assert_eq!(parsed.po_number.as_deref(), Some("PO/2026/1"));
    }

    #[test]
    fn parse_llm_json_dengan_teks_pembuka() {
        let raw = "Berikut hasilnya:\n{\"po_number\": \"PO/2026/2\"}\nSemoga membantu.";
        let parsed = parse_llm_json(raw).unwrap();
        assert_eq!(parsed.po_number.as_deref(), Some("PO/2026/2"));
    }

    #[test]
    fn parse_llm_json_rusak_menghasilkan_error() {
        assert!(parse_llm_json("ini bukan json").is_err());
    }

    #[test]
    fn satu_field_salah_tipe_tidak_menggugurkan_seluruh_dokumen() {
        // LLM mengembalikan nominal sebagai string berformat Indonesia dan qty
        // sebagai string — dengan deserializer ketat, dokumen ini gagal total.
        let raw = r#"{
            "po_number": "PO/2026/99",
            "total_amount": "1.500.000",
            "subtotal": "Rp 1.250.000",
            "items": [
                {"description": "Baut M8", "qty": "10", "unit_price": "12.500", "line_total": 125000}
            ]
        }"#;
        let parsed = parse_llm_json(raw).expect("dokumen harus tetap terparse");
        assert_eq!(parsed.total_amount, Some(1_500_000));
        assert_eq!(parsed.subtotal, Some(1_250_000));
        assert_eq!(parsed.items[0].qty, Some(10.0));
        assert_eq!(parsed.items[0].unit_price, Some(12_500));
    }

    #[test]
    fn field_tak_terpahami_menjadi_none_bukan_error() {
        // Nilai yang benar-benar tidak masuk akal menjadi None (ditangani validasi
        // sebagai field hilang), bukan error yang membuang seluruh dokumen.
        let raw = r#"{"po_number": "PO/2026/1", "total_amount": "tidak ada", "tax_rate": [1,2]}"#;
        let parsed = parse_llm_json(raw).expect("dokumen harus tetap terparse");
        assert_eq!(parsed.po_number.as_deref(), Some("PO/2026/1"));
        assert_eq!(parsed.total_amount, None);
        assert_eq!(parsed.tax_rate, None);
    }

    #[test]
    fn supplier_string_diterima_sebagai_nama() {
        let raw = r#"{"po_number": "PO/2026/1", "supplier": "PT Maju Bersama"}"#;
        let parsed = parse_llm_json(raw).expect("supplier string harus terparse");
        assert_eq!(
            parsed.supplier.and_then(|s| s.name).as_deref(),
            Some("PT Maju Bersama")
        );
    }

    #[test]
    fn item_rusak_dilewati_item_baik_tetap_dipakai() {
        let raw = r#"{
            "po_number": "PO/2026/1",
            "items": [42, {"description": "Oli Mesin", "qty": 2, "unit_price": 85000}]
        }"#;
        let parsed = parse_llm_json(raw).expect("item rusak harus dilewati");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].description.as_deref(), Some("Oli Mesin"));
    }

    #[test]
    fn perhitungan_aritmatika_pada_item() {
        let item = NormalizedItem {
            qty: Some(12.0),
            unit_price: Some(Rupiah(85_000)),
            line_total: Some(Rupiah(1_020_000)),
            ..Default::default()
        };
        assert_eq!(item.arithmetic_error(), Some(Rupiah(0)));

        let salah = NormalizedItem {
            qty: Some(12.0),
            unit_price: Some(Rupiah(85_000)),
            line_total: Some(Rupiah(1_000_000)),
            ..Default::default()
        };
        assert_eq!(salah.arithmetic_error(), Some(Rupiah(-20_000)));
    }

    #[test]
    fn expected_total_aritmatika() {
        let po = NormalizedPo {
            subtotal: Some(Rupiah(2_270_000)),
            tax_amount: Some(Rupiah(249_700)),
            shipping: Some(Rupiah(20_000)),
            discount: Some(Rupiah(10_000)),
            total_amount: Some(Rupiah(2_529_700)),
            ..Default::default()
        };
        assert_eq!(po.expected_total(), Rupiah(2_529_700));
    }
}
