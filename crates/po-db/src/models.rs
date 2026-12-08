//! Model baris database (mirror dari `migrations/0001_init.sql`).
//!
//! Tipe uang di sini `i64` dan **bukan** `po_core::Rupiah`, karena `sqlx::FromRow`
//! membutuhkan tipe yang bisa di-decode langsung. Konversi ke domain dilakukan
//! eksplisit di `repo` (lihat `impl From<PurchaseOrderRow> for po_core::NormalizedPo`),
//! sehingga batas antara "data tersimpan" dan "aturan bisnis" tetap jelas.

use chrono::NaiveDate;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub password_hash: String,
    pub role: String,
    pub is_active: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SupplierRow {
    pub id: i64,
    pub name: String,
    pub name_norm: String,
    pub npwp: Option<String>,
    pub address: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub status: String,
    pub created_at: String,
}

impl From<SupplierRow> for po_core::supplier_match::SupplierCandidate {
    fn from(r: SupplierRow) -> Self {
        po_core::supplier_match::SupplierCandidate {
            id: r.id,
            name: r.name,
            name_norm: r.name_norm,
            npwp: r.npwp,
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PurchaseOrderRow {
    pub id: i64,
    pub po_number: String,
    pub po_date: String,
    pub supplier_id: Option<i64>,
    pub buyer_name: Option<String>,
    pub buyer_npwp: Option<String>,
    pub subtotal: i64,
    pub tax_rate: f64,
    pub tax_amount: i64,
    pub shipping: i64,
    pub discount: i64,
    pub total_amount: i64,
    pub currency: String,
    pub payment_terms: Option<String>,
    pub delivery_date: Option<String>,
    pub notes: Option<String>,
    /// `'normal'` | `'urgent'` (migrasi 0003).
    pub priority: String,
    /// `'dokumen'` | `'manual'` | `'dataset'` | NULL bila tidak diketahui.
    pub priority_source: Option<String>,
    pub status: String,
    pub created_by: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PoItemRow {
    pub id: i64,
    pub po_id: i64,
    pub line_no: i64,
    pub description: String,
    pub qty: f64,
    pub unit: Option<String>,
    pub unit_price: i64,
    pub line_total: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AttachmentRow {
    pub id: i64,
    pub po_id: Option<i64>,
    pub job_id: Option<i64>,
    pub file_path: String,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub page_count: Option<i64>,
    /// Catatan operator saat mengunggah (migrasi 0004). `None` untuk lampiran yang
    /// dibuat pipeline dari CLI, yang memang tidak punya formulir catatan.
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ExtractionJobRow {
    pub id: i64,
    pub po_id: Option<i64>,
    pub attachment_id: Option<i64>,
    pub status: String,
    pub ocr_engine: Option<String>,
    pub llm_provider: Option<String>,
    pub llm_model: Option<String>,
    pub prompt_version: Option<String>,
    pub raw_ocr_text: Option<String>,
    pub raw_llm_output: Option<String>,
    pub overall_confidence: Option<f64>,
    pub error_message: Option<String>,
    pub tokens_used: Option<i64>,
    pub latency_ms: Option<i64>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ExtractionFieldRow {
    pub id: i64,
    pub job_id: i64,
    pub field_path: String,
    pub raw_value: Option<String>,
    pub normalized_value: Option<String>,
    pub confidence: f64,
    pub validation_flags: Option<String>,
    pub page: Option<i64>,
    pub bbox_x0: Option<f64>,
    pub bbox_y0: Option<f64>,
    pub bbox_x1: Option<f64>,
    pub bbox_y1: Option<f64>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AuditEntryRow {
    pub id: i64,
    pub job_id: Option<i64>,
    pub po_id: Option<i64>,
    pub user_id: Option<i64>,
    pub field_path: String,
    pub machine_value: Option<String>,
    pub final_value: Option<String>,
    pub action: String,
    pub created_at: String,
}

/// Data yang dibutuhkan untuk membuat PO baru (hasil ekstraksi yang sudah divalidasi).
#[derive(Debug, Clone)]
pub struct NewPurchaseOrder {
    pub po_number: String,
    pub po_date: NaiveDate,
    pub supplier_id: Option<i64>,
    pub buyer_name: Option<String>,
    pub buyer_npwp: Option<String>,
    pub subtotal: i64,
    pub tax_rate: f64,
    pub tax_amount: i64,
    pub shipping: i64,
    pub discount: i64,
    pub total_amount: i64,
    pub currency: String,
    pub payment_terms: Option<String>,
    pub delivery_date: Option<NaiveDate>,
    pub notes: Option<String>,
    pub priority: po_core::Priority,
    pub priority_source: po_core::PrioritySource,
    pub status: String,
    pub created_by: Option<i64>,
    pub items: Vec<NewPoItem>,
}

#[derive(Debug, Clone)]
pub struct NewPoItem {
    pub line_no: u32,
    pub description: String,
    pub qty: f64,
    pub unit: Option<String>,
    pub unit_price: i64,
    pub line_total: i64,
}

/// Ubah baris database menjadi domain untuk ditampilkan/dihitung ulang.
pub fn row_to_normalized(
    po: &PurchaseOrderRow,
    items: &[PoItemRow],
    supplier: Option<&SupplierRow>,
) -> po_core::NormalizedPo {
    po_core::NormalizedPo {
        po_number: Some(po.po_number.clone()),
        po_date: chrono::NaiveDate::parse_from_str(&po.po_date, "%Y-%m-%d").ok(),
        supplier: supplier.map(|s| po_core::NormalizedSupplier {
            name: s.name.clone(),
            name_norm: s.name_norm.clone(),
            npwp: s.npwp.clone(),
            address: s.address.clone(),
            email: s.email.clone(),
            phone: s.phone.clone(),
        }),
        buyer: po
            .buyer_name
            .as_ref()
            .map(|name| po_core::NormalizedSupplier {
                name: name.clone(),
                name_norm: po_core::normalize::normalize_supplier_name(name),
                npwp: po.buyer_npwp.clone(),
                address: None,
                email: None,
                phone: None,
            }),
        items: items
            .iter()
            .map(|i| po_core::NormalizedItem {
                line_no: i.line_no as u32,
                description: i.description.clone(),
                qty: Some(i.qty),
                unit: i.unit.clone(),
                unit_price: Some(po_core::Rupiah(i.unit_price)),
                line_total: Some(po_core::Rupiah(i.line_total)),
            })
            .collect(),
        subtotal: Some(po_core::Rupiah(po.subtotal)),
        tax_rate: Some(po.tax_rate),
        tax_amount: Some(po_core::Rupiah(po.tax_amount)),
        shipping: Some(po_core::Rupiah(po.shipping)),
        discount: Some(po_core::Rupiah(po.discount)),
        total_amount: Some(po_core::Rupiah(po.total_amount)),
        currency: po.currency.clone(),
        payment_terms: po.payment_terms.clone(),
        delivery_date: po
            .delivery_date
            .as_ref()
            .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()),
        notes: po.notes.clone(),
        // Prioritas bukan hasil ekstraksi ulang, tetapi keadaan yang **tersimpan**: ia
        // dibawa supaya keputusan yang dibuat dari PO tersimpan (mis. urutan antrean)
        // tidak perlu membaca database lagi. `priority_source` sengaja tidak ikut:
        // `NormalizedPo` adalah bentuk nilai, bukan metadata asal-usul.
        priority: po_core::Priority::from_db_lenient(Some(po.priority.as_str())),
        warnings: Vec::new(),
    }
}
