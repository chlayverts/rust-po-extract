//! # po-core
//!
//! Inti domain sistem ekstraksi Purchase Order.
//!
//! Prinsip modul ini (sengaja dibuat ketat):
//!
//! 1. **Tanpa I/O.** Tidak ada file, jaringan, atau database. Semua fungsi murni sehingga
//!    seluruh aturan bisnis dapat diuji tanpa Tesseract, tanpa API key, dan tanpa DB.
//! 2. **Uang selalu `Rupiah` (i64)**, tidak pernah `f64`. PO adalah dokumen keuangan:
//!    `0.1 + 0.2 != 0.3` akan membuat rekonsiliasi total gagal dan audit tidak bisa dipercaya.
//! 3. **Hasil LLM tidak pernah dipercaya.** Semua nilai masuk sebagai `RawExtraction`
//!    (string apa adanya), lalu dinormalisasi, lalu divalidasi, lalu diberi skor.
//!
//! Modul:
//! - [`money`] — tipe `Rupiah` dan parser angka Indonesia ("1.250.000,00" → 1250000)
//! - [`date`] — parser tanggal Indonesia ("20 November 2026" → 2026-11-20)
//! - [`npwp`] — normalisasi NPWP 15 digit
//! - [`robustness`] — pemeriksaan awal berkas untuk uji ketahanan (E6): tolak berkas
//!   kosong/terenkripsi/terlalu besar dengan pesan yang dapat ditindaklanjuti
//! - [`normalize`] — pembersihan teks, nomor PO, nama supplier, satuan
//! - [`schema`] — kontrak JSON antara LLM dan aplikasi (raw + ternormalisasi)
//! - [`validate`] — aturan V1–V8 (aritmatika & format)
//! - [`confidence`] — perhitungan skor & keputusan auto-accept/review/reject
//! - [`priority`] — prioritas dokumen (PO bertanda SEGERA) dan dasar penetapannya
//! - [`supplier_match`] — pencocokan nama supplier ke master data
#![forbid(unsafe_code)]

pub mod confidence;
pub mod date;
pub mod money;
pub mod normalize;
pub mod npwp;
pub mod priority;
pub mod robustness;
pub mod schema;
pub mod supplier_match;
pub mod validate;

pub use confidence::{
    document_score, score_document_fields, score_field, Decision, FieldScore, FieldSignals,
    Thresholds,
};
pub use money::{parse_qty, parse_rupiah, Rupiah};
pub use priority::{decide, read_priority, Priority, PriorityDecision, PrioritySource};
pub use schema::{
    BuyerRaw, ItemRaw, NormalizedItem, NormalizedPo, NormalizedSupplier, RawExtraction, RawSupplier,
};
pub use validate::{Finding, Severity, ValidationContext};

/// Versi skema JSON hasil ekstraksi. Dinaikkan bila ada perubahan yang memutus kompatibilitas,
/// dan disimpan bersama setiap job agar hasil eksperimen lama tetap bisa ditafsirkan.
pub const SCHEMA_VERSION: &str = "1.0";
