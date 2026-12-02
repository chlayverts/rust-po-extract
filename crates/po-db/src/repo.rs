//! Repository: satu tempat untuk seluruh query.
//!
//! Semua penulisan yang melibatkan lebih dari satu tabel memakai transaksi, karena
//! PO tanpa item (atau sebaliknya) adalah data yang tidak bisa diaudit.

use sqlx::SqlitePool;
use std::collections::HashMap;

use crate::error::DbError;
use crate::models::*;

/// Jumlah PO per status (untuk dashboard).
pub async fn count_by_status(pool: &SqlitePool) -> Result<HashMap<String, i64>, DbError> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, COUNT(*) FROM purchase_orders GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Satu baris daftar PO: data PO + nama supplier (hasil JOIN yang sudah di-flatten).
#[derive(Debug, Clone)]
pub struct PoListEntry {
    pub po: PurchaseOrderRow,
    pub supplier_name: Option<String>,
}

/// Daftar PO terbaru untuk tabel di antarmuka.
///
/// Catatan performa: nama supplier diambil per baris (N+1 query). Untuk data skripsi
/// (ratusan PO) ini tidak terasa, dan jauh lebih mudah dibaca/dijelaskan dibanding JOIN
/// manual dengan puluhan kolom. Jika dataset tumbuh, ganti dengan satu query JOIN.
pub async fn list_recent(pool: &SqlitePool, limit: i64) -> Result<Vec<PoListEntry>, DbError> {
    let rows = sqlx::query_as::<_, PurchaseOrderRow>(
        "SELECT * FROM purchase_orders ORDER BY po_date DESC, id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for po in rows {
        let supplier_name: Option<String> = match po.supplier_id {
            Some(sid) => sqlx::query_as::<_, (String,)>("SELECT name FROM suppliers WHERE id = ?1")
                .bind(sid)
                .fetch_optional(pool)
                .await?
                .map(|r| r.0),
            None => None,
        };
        out.push(PoListEntry { po, supplier_name });
    }
    Ok(out)
}

/// Ambil satu PO berdasarkan id.
pub async fn get_po(pool: &SqlitePool, id: i64) -> Result<Option<PurchaseOrderRow>, DbError> {
    let row = sqlx::query_as::<_, PurchaseOrderRow>("SELECT * FROM purchase_orders WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Ambil PO berdasarkan nomor (dipakai aturan duplikat V8).
pub async fn find_po_number(pool: &SqlitePool, po_number: &str) -> Result<Option<i64>, DbError> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
            .bind(po_number)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|r| r.0))
}

/// Ambil item sebuah PO, terurut menurut `line_no`.
pub async fn items_of(pool: &SqlitePool, po_id: i64) -> Result<Vec<PoItemRow>, DbError> {
    let rows = sqlx::query_as::<_, PoItemRow>(
        "SELECT * FROM po_items WHERE po_id = ?1 ORDER BY line_no",
    )
    .bind(po_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Ambil semua supplier sebagai kandidat pencocokan.
pub async fn supplier_candidates(
    pool: &SqlitePool,
) -> Result<Vec<po_core::supplier_match::SupplierCandidate>, DbError> {
    let rows = sqlx::query_as::<_, SupplierRow>("SELECT * FROM suppliers ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Simpan PO baru beserta itemnya dalam satu transaksi.
///
/// Mengembalikan `id` PO yang baru dibuat. Bila salah satu item gagal disimpan,
/// seluruh perubahan dibatalkan — tidak ada PO tanpa item.
pub async fn insert_po(pool: &SqlitePool, new: &NewPurchaseOrder) -> Result<i64, DbError> {
    let mut tx = pool.begin().await?;

    let rec = sqlx::query(
        "INSERT INTO purchase_orders
           (po_number, po_date, supplier_id, buyer_name, buyer_npwp, subtotal, tax_rate,
            tax_amount, shipping, discount, total_amount, currency, payment_terms,
            delivery_date, notes, status, created_by)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
    )
    .bind(&new.po_number)
    .bind(new.po_date.format("%Y-%m-%d").to_string())
    .bind(new.supplier_id)
    .bind(&new.buyer_name)
    .bind(&new.buyer_npwp)
    .bind(new.subtotal)
    .bind(new.tax_rate)
    .bind(new.tax_amount)
    .bind(new.shipping)
    .bind(new.discount)
    .bind(new.total_amount)
    .bind(&new.currency)
    .bind(&new.payment_terms)
    .bind(new.delivery_date.map(|d| d.format("%Y-%m-%d").to_string()))
    .bind(&new.notes)
    .bind(&new.status)
    .bind(new.created_by)
    .execute(&mut *tx)
    .await
    .map_err(map_constraint)?;

    let po_id = rec.last_insert_rowid();

    for item in &new.items {
        sqlx::query(
            "INSERT INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(po_id)
        .bind(item.line_no as i64)
        .bind(&item.description)
        .bind(item.qty)
        .bind(&item.unit)
        .bind(item.unit_price)
        .bind(item.line_total)
        .execute(&mut *tx)
        .await
        .map_err(map_constraint)?;
    }

    tx.commit().await?;
    tracing::info!(po_id, po_number = %new.po_number, "PO tersimpan");
    Ok(po_id)
}

/// Ambil atau buat supplier berdasarkan (npwp, name_norm).
pub async fn upsert_supplier(
    pool: &SqlitePool,
    name: &str,
    npwp: Option<&str>,
) -> Result<i64, DbError> {
    if let Some(npwp) = npwp {
        if let Some((id,)) = sqlx::query_as::<_, (i64,)>("SELECT id FROM suppliers WHERE npwp = ?1")
            .bind(npwp)
            .fetch_optional(pool)
            .await?
        {
            return Ok(id);
        }
    }

    let name_norm = po_core::normalize::normalize_supplier_name(name);
    if let Some((id,)) =
        sqlx::query_as::<_, (i64,)>("SELECT id FROM suppliers WHERE name_norm = ?1")
            .bind(&name_norm)
            .fetch_optional(pool)
            .await?
    {
        return Ok(id);
    }

    let rec = sqlx::query(
        "INSERT INTO suppliers (name, name_norm, npwp, status) VALUES (?1, ?2, ?3, 'unverified')",
    )
    .bind(name)
    .bind(&name_norm)
    .bind(npwp)
    .execute(pool)
    .await
    .map_err(map_constraint)?;

    Ok(rec.last_insert_rowid())
}

/// Perbarui status PO (draft → needs_review → approved, dst).
pub async fn set_status(pool: &SqlitePool, po_id: i64, status: &str) -> Result<(), DbError> {
    let affected = sqlx::query(
        "UPDATE purchase_orders SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
    )
    .bind(status)
    .bind(po_id)
    .execute(pool)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(DbError::NotFound(format!("PO id {po_id}")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Job ekstraksi & jejak audit
// ---------------------------------------------------------------------------

/// Buat job ekstraksi baru (status `queued`).
pub async fn create_job(
    pool: &SqlitePool,
    file_name: &str,
    file_path: &str,
    sha256: &str,
    size_bytes: i64,
) -> Result<i64, DbError> {
    let mut tx = pool.begin().await?;

    let att = sqlx::query(
        "INSERT INTO attachments (file_path, file_name, mime_type, size_bytes, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(file_path)
    .bind(file_name)
    .bind(guess_mime(file_name))
    .bind(size_bytes)
    .bind(sha256)
    .execute(&mut *tx)
    .await?;
    let attachment_id = att.last_insert_rowid();

    let job = sqlx::query(
        "INSERT INTO extraction_jobs (attachment_id, status) VALUES (?1, 'queued')",
    )
    .bind(attachment_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(job.last_insert_rowid())
}

/// Catat hasil OCR mentah pada job.
pub async fn set_job_ocr(
    pool: &SqlitePool,
    job_id: i64,
    engine: &str,
    text: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE extraction_jobs SET status = 'extracting', ocr_engine = ?1, raw_ocr_text = ?2
          WHERE id = ?3",
    )
    .bind(engine)
    .bind(text)
    .bind(job_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Catat keluaran LLM mentah dan metriknya.
pub async fn set_job_llm(
    pool: &SqlitePool,
    job_id: i64,
    provider: &str,
    model: &str,
    prompt_version: &str,
    raw_output: &str,
    tokens_used: Option<i64>,
    latency_ms: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE extraction_jobs
            SET status = 'validating', llm_provider = ?1, llm_model = ?2, prompt_version = ?3,
                raw_llm_output = ?4, tokens_used = ?5, latency_ms = ?6
          WHERE id = ?7",
    )
    .bind(provider)
    .bind(model)
    .bind(prompt_version)
    .bind(raw_output)
    .bind(tokens_used)
    .bind(latency_ms)
    .bind(job_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Simpan hasil skoring per field (tabel `extraction_fields`).
pub async fn insert_fields(
    pool: &SqlitePool,
    job_id: i64,
    fields: &[(String, Option<String>, Option<String>, f64, Vec<String>)],
) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    for (path, raw, normalized, confidence, flags) in fields {
        sqlx::query(
            "INSERT INTO extraction_fields
               (job_id, field_path, raw_value, normalized_value, confidence, validation_flags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(job_id)
        .bind(path)
        .bind(raw)
        .bind(normalized)
        .bind(confidence)
        .bind(serde_json::to_string(flags).unwrap_or_else(|_| "[]".into()))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Selesaikan job: set status akhir, skor keseluruhan, dan waktu selesai.
pub async fn finish_job(
    pool: &SqlitePool,
    job_id: i64,
    status: &str,
    overall_confidence: Option<f64>,
    po_id: Option<i64>,
    error: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE extraction_jobs
            SET status = ?1, overall_confidence = ?2, po_id = ?3, error_message = ?4,
                finished_at = datetime('now')
          WHERE id = ?5",
    )
    .bind(status)
    .bind(overall_confidence)
    .bind(po_id)
    .bind(error)
    .bind(job_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Ambil job (untuk polling progres di antarmuka).
pub async fn get_job(pool: &SqlitePool, job_id: i64) -> Result<Option<ExtractionJobRow>, DbError> {
    let row =
        sqlx::query_as::<_, ExtractionJobRow>("SELECT * FROM extraction_jobs WHERE id = ?1")
            .bind(job_id)
            .fetch_optional(pool)
            .await?;
    Ok(row)
}

/// Catat koreksi operator (jejak audit: nilai mesin vs nilai final).
pub async fn insert_audit(
    pool: &SqlitePool,
    job_id: Option<i64>,
    po_id: Option<i64>,
    user_id: Option<i64>,
    field_path: &str,
    machine_value: Option<&str>,
    final_value: Option<&str>,
    action: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO audit_entries
           (job_id, po_id, user_id, field_path, machine_value, final_value, action)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .bind(job_id)
    .bind(po_id)
    .bind(user_id)
    .bind(field_path)
    .bind(machine_value)
    .bind(final_value)
    .bind(action)
    .execute(pool)
    .await
    .map_err(map_constraint)?;
    Ok(())
}

/// Baca pengaturan aplikasi.
pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>, DbError> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM app_settings WHERE key = ?1")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.0))
}

fn guess_mime(file_name: &str) -> &'static str {
    let lower = file_name.to_lowercase();
    if lower.ends_with(".pdf") {
        "application/pdf"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "application/octet-stream"
    }
}

/// Terjemahkan pelanggaran UNIQUE/CHECK menjadi pesan yang bisa ditampilkan ke pengguna.
fn map_constraint(e: sqlx::Error) -> DbError {
    if let sqlx::Error::Database(db_err) = &e {
        let msg = db_err.message();
        if msg.contains("UNIQUE") {
            return DbError::Constraint(format!("data sudah ada: {msg}"));
        }
        if msg.contains("CHECK") {
            return DbError::Constraint(format!("nilai tidak diizinkan: {msg}"));
        }
        if msg.contains("FOREIGN KEY") {
            return DbError::Constraint(format!("referensi tidak valid: {msg}"));
        }
    }
    DbError::Sqlx(e)
}
