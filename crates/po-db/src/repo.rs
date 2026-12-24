//! Repository: satu tempat untuk seluruh query.
//!
//! Semua penulisan yang melibatkan lebih dari satu tabel memakai transaksi, karena
//! PO tanpa item (atau sebaliknya) adalah data yang tidak bisa diaudit.

use sqlx::{Sqlite, SqlitePool};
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

/// Peta `id → nama` seluruh supplier dalam **satu** query.
///
/// Sebelumnya setiap baris daftar PO menanyakan namanya sendiri (N+1): satu halaman
/// berisi 20 PO berarti 21 query. `suppliers` adalah master data kecil (puluhan sampai
/// ratusan baris), jadi satu query untuk semuanya lebih murah — dan tetap tanpa SQL
/// dinamis, sehingga tidak perlu merakit daftar `IN (?,?,…)` yang panjangnya berubah.
async fn peta_nama_supplier(pool: &SqlitePool) -> Result<HashMap<i64, String>, DbError> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM suppliers")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Nama supplier untuk satu baris, dari peta yang sudah dimuat.
fn nama_supplier(peta: &HashMap<i64, String>, supplier_id: Option<i64>) -> Option<String> {
    supplier_id.and_then(|sid| peta.get(&sid).cloned())
}

/// Daftar PO terbaru untuk tabel di antarmuka.
///
/// Nama supplier diselesaikan dari satu peta (`peta_nama_supplier`), bukan satu query
/// per baris. Kalau `suppliers` kelak tumbuh besar, ganti peta itu menjadi JOIN — perilaku
/// fungsi ini tidak berubah.
pub async fn list_recent(pool: &SqlitePool, limit: i64) -> Result<Vec<PoListEntry>, DbError> {
    let rows = sqlx::query_as::<_, PurchaseOrderRow>(
        "SELECT * FROM purchase_orders ORDER BY po_date DESC, id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;

    let peta = peta_nama_supplier(pool).await?;
    Ok(rows
        .into_iter()
        .map(|po| {
            let supplier_name = nama_supplier(&peta, po.supplier_id);
            PoListEntry { po, supplier_name }
        })
        .collect())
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
    let row: Option<(i64,)> = sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
        .bind(po_number)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.0))
}

/// Ambil item sebuah PO, terurut menurut `line_no`.
pub async fn items_of(pool: &SqlitePool, po_id: i64) -> Result<Vec<PoItemRow>, DbError> {
    let rows =
        sqlx::query_as::<_, PoItemRow>("SELECT * FROM po_items WHERE po_id = ?1 ORDER BY line_no")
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
    let mut tx = crate::transaksi_tulis(pool).await?;

    let rec = sqlx::query(
        "INSERT INTO purchase_orders
           (po_number, po_date, supplier_id, buyer_name, buyer_npwp, subtotal, tax_rate,
            tax_amount, shipping, discount, total_amount, currency, payment_terms,
            delivery_date, notes, priority, priority_source, status, created_by)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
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
    .bind(new.priority.as_str())
    .bind(new.priority_source.to_db())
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
/// Status PO yang diizinkan skema (`CHECK` di DDL). Divalidasi di Rust juga agar
/// galatnya jelas dan tidak bergantung pada pesan SQLite.
///
/// Catatan: pipeline **tidak pernah** menulis `approved`. Status itu hanya dihasilkan
/// oleh tindakan manusia di halaman review (lihat `docs/09` §4.4).
pub const PO_STATUSES: [&str; 6] = [
    "draft",
    "extracted",
    "needs_review",
    "auto_accepted",
    "approved",
    "rejected",
];

/// Tetapkan prioritas PO. Hanya dipakai untuk penetapan **manual** oleh operator; hasil
/// bacaan mesin masuk lewat `insert_po` bersama field lain.
///
/// Menaikkan ke `urgent` selalu boleh (dokumen hanya diperiksa lebih awal), sedangkan
/// penurunan ke `normal` sengaja tidak dibatasi kode — keputusan politik pengadaan,
/// bukan keputusan sistem. Yang dijaga: setiap perubahan harus lewat jalur ini supaya
/// `priority_source` ikut tercatat dan tidak ada nilai `urgent` tanpa asal-usul.
pub async fn set_priority(
    pool: &SqlitePool,
    po_id: i64,
    priority: po_core::Priority,
    source: po_core::PrioritySource,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE purchase_orders SET priority = ?1, priority_source = ?2,
         updated_at = datetime('now') WHERE id = ?3",
    )
    .bind(priority.as_str())
    .bind(source.to_db())
    .bind(po_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_status(pool: &SqlitePool, po_id: i64, status: &str) -> Result<(), DbError> {
    if !PO_STATUSES.contains(&status) {
        return Err(DbError::Constraint(format!(
            "status '{status}' tidak dikenal"
        )));
    }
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

/// Ubah status PO **dan** tulis jejak auditnya dalam satu transaksi.
///
/// Keputusan tinjauan (setujui/tolak) adalah klaim penelitian human-in-the-loop:
/// status tanpa jejak audit tidak dapat dihitung ulang untuk BAB 5. Versi sebelumnya
/// mengubah status dulu lalu menulis audit terpisah — bila penulisan audit gagal
/// (atau proses mati di antaranya), status sudah berubah tanpa jejak. Di sini
/// keduanya commit bersama atau tidak sama sekali.
pub async fn set_status_with_audit(
    pool: &SqlitePool,
    po_id: i64,
    status: &str,
    job_id: Option<i64>,
    user_id: Option<i64>,
    old_status: &str,
    action: &str,
) -> Result<(), DbError> {
    if !PO_STATUSES.contains(&status) {
        return Err(DbError::Constraint(format!(
            "status '{status}' tidak dikenal"
        )));
    }
    let mut tx = crate::transaksi_tulis(pool).await?;
    let affected = sqlx::query(
        "UPDATE purchase_orders SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
    )
    .bind(status)
    .bind(po_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(DbError::NotFound(format!("PO id {po_id}")));
    }
    insert_audit_tx(
        &mut tx,
        job_id,
        Some(po_id),
        user_id,
        "status",
        Some(old_status),
        Some(status),
        action,
    )
    .await?;
    tx.commit().await?;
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
    let mut tx = crate::transaksi_tulis(pool).await?;

    // Lampiran dengan SHA-256 yang sama dipakai ulang, tidak dibuat baru.
    //
    // Kenapa penting: sebelumnya setiap ekstraksi selalu menambah lampiran. Untuk berkas
    // yang berasal dari unggahan web, `link_job_attachment` lalu memindahkan job ke lampiran
    // unggahan, sehingga lampiran baru itu tertinggal **tanpa job** — dan `pending_uploads`
    // (yang mencari "lampiran tanpa job") memungutnya lagi pada putaran worker berikutnya.
    // Akibatnya berkas yang sama diekstrak terus-menerus tanpa henti, dan setiap putaran
    // memanggil OCR + LLM lagi.
    let ada: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM attachments WHERE sha256 = ?1 ORDER BY id ASC LIMIT 1")
            .bind(sha256)
            .fetch_optional(&mut *tx)
            .await?;

    let attachment_id = match ada {
        Some((id,)) => id,
        None => {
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
            att.last_insert_rowid()
        }
    };

    let job =
        sqlx::query("INSERT INTO extraction_jobs (attachment_id, status) VALUES (?1, 'queued')")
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

/// Satu baris skor field: (path, nilai mentah, nilai ternormalisasi, keyakinan, flag validasi).
///
/// Alias ini membuat tanda tangan `insert_fields` tetap terbaca; tanpa alias, tipe majemuk
/// sepanjang ini dianggap `clippy::type_complexity` dan lebih sulit ditinjau.
pub type FieldScoreRow = (String, Option<String>, Option<String>, f64, Vec<String>);

/// Catat keluaran LLM mentah dan metriknya.
#[allow(clippy::too_many_arguments)] // satu baris tabel = satu argumen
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
    fields: &[FieldScoreRow],
) -> Result<(), DbError> {
    let mut tx = crate::transaksi_tulis(pool).await?;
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

/// Kaitkan job ke lampiran yang SUDAH ada (unggahan lewat web) alih-alih membuat
/// baris `attachments` baru.
///
/// Diperlukan karena dua jalur berbeda dapat menghasilkan job ekstraksi:
/// - `create_job` — berkas dari CLI, lampiran dibuat di sini;
/// - `extract` dari antrean unggahan — lampiran sudah tercatat, hanya perlu dikaitkan.
///
/// Tanpa ini, satu berkas yang diunggah lalu diekstraksi akan muncul dua kali di
/// `attachments`, dan pratinjau dokumen bisa menunjuk salinan yang salah.
pub async fn link_job_attachment(
    pool: &SqlitePool,
    job_id: i64,
    attachment_id: i64,
) -> Result<(), DbError> {
    let affected = sqlx::query("UPDATE extraction_jobs SET attachment_id = ?1 WHERE id = ?2")
        .bind(attachment_id)
        .bind(job_id)
        .execute(pool)
        .await?
        .rows_affected();
    if affected == 0 {
        return Err(DbError::NotFound(format!("job #{job_id}")));
    }
    Ok(())
}

/// Cari lampiran **tertua** dengan SHA-256 tertentu.
///
/// Dipakai saat berkas diekstraksi: bila berkas yang sama pernah diunggah lewat web,
/// lampiran unggahan itulah yang harus ditunjuk pratinjau. Versi terbaru bisa jadi
/// salinan yang baru saja dibuat `create_job` untuk ekstraksi ini sendiri.
pub async fn oldest_attachment_by_sha(
    pool: &SqlitePool,
    sha256: &str,
) -> Result<Option<i64>, DbError> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM attachments WHERE sha256 = ?1 ORDER BY id ASC LIMIT 1")
            .bind(sha256)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|r| r.0))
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

/// Berapa kali sebuah job boleh gagal sebelum dianggap **final** dan hanya bisa dicoba
/// lagi atas permintaan operator.
///
/// Tiga, bukan tak terbatas: percobaan otomatis harus berhenti sebelum biaya API dan
/// waktu worker habis untuk berkas yang memang tidak bisa diproses (PDF terenkripsi,
/// hasil pindai buram). Angka ini juga yang membuat dasbor tidak selamanya merah.
pub const MAKS_KEGAGALAN_OTOMATIS: i64 = 3;

/// Jeda sebelum percobaan ulang ke-`kegagalan_ke` (0-based), dalam detik.
///
/// Naik, bukan tetap: kegagalan LLM biasanya karena layanan sedang sibuk, dan mencoba
/// lagi 30 detik kemudian lebih berguna daripada tiga kali dalam 30 detik.
fn jeda_ulang_detik(kegagalan_ke: i64) -> i64 {
    match kegagalan_ke {
        0 => 30,
        1 => 120,
        _ => 600,
    }
}

/// Jumlah kegagalan yang sudah tercatat untuk satu lampiran.
async fn hitung_kegagalan(pool: &SqlitePool, attachment_id: i64) -> Result<i64, DbError> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM extraction_jobs WHERE attachment_id = ?1 AND status = 'failed'",
    )
    .bind(attachment_id)
    .fetch_one(pool)
    .await?;
    Ok(n)
}

/// Tandai job gagal, dan bila `boleh_ulang` jadwalkan percobaan ulang otomatis.
///
/// Mengembalikan `true` bila job akan dicoba lagi. `boleh_ulang = false` dipakai untuk
/// kegagalan yang **pasti berulang** bila diulang (PDF terenkripsi, teks OCR terlalu
/// pendek, keluaran model yang tidak sesuai skema): mencoba lagi hanya membakar biaya
/// dan menutupi masalah dari operator.
pub async fn finish_job_gagal(
    pool: &SqlitePool,
    job_id: i64,
    pesan: &str,
    boleh_ulang: bool,
) -> Result<bool, DbError> {
    let baris: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT attachment_id FROM extraction_jobs WHERE id = ?1")
            .bind(job_id)
            .fetch_optional(pool)
            .await?;
    let kegagalan = match baris.and_then(|(a,)| a) {
        Some(id) => hitung_kegagalan(pool, id).await?,
        None => 0,
    };
    let akan_ulang = boleh_ulang && kegagalan + 1 < MAKS_KEGAGALAN_OTOMATIS;
    let jeda = akan_ulang.then(|| format!("+{} seconds", jeda_ulang_detik(kegagalan)));

    sqlx::query(
        "UPDATE extraction_jobs
            SET status = 'failed', error_message = ?2, finished_at = datetime('now'),
                next_attempt_at = CASE WHEN ?3 IS NULL THEN NULL ELSE datetime('now', ?3) END
          WHERE id = ?1",
    )
    .bind(job_id)
    .bind(pesan)
    .bind(jeda)
    .execute(pool)
    .await?;
    Ok(akan_ulang)
}

/// Satu lampiran yang job terakhirnya gagal dan sudah waktunya dicoba lagi.
#[derive(Debug, Clone)]
pub struct RetryEntry {
    pub job_id: i64,
    pub attachment_id: i64,
    pub file_name: String,
    pub file_path: String,
    pub kegagalan: i64,
}

/// Lampiran yang job **terakhirnya** gagal dan jadwal ulangnya sudah tiba.
///
/// Hanya job terakhir per lampiran yang dipertimbangkan: kalau percobaan ulang sudah
/// berhasil, job lama yang gagal tidak boleh menghidupkan kembali antrean.
pub async fn perlu_dicoba_ulang(pool: &SqlitePool, limit: i64) -> Result<Vec<RetryEntry>, DbError> {
    let rows: Vec<(i64, i64, String, String, i64)> = sqlx::query_as(
        "SELECT j.id, a.id, a.file_name, a.file_path,
                (SELECT COUNT(*) FROM extraction_jobs x
                  WHERE x.attachment_id = a.id AND x.status = 'failed')
           FROM extraction_jobs j
           JOIN attachments a ON a.id = j.attachment_id
          WHERE j.status = 'failed'
            AND j.next_attempt_at IS NOT NULL
            AND j.next_attempt_at <= datetime('now')
            AND j.id = (SELECT MAX(y.id) FROM extraction_jobs y WHERE y.attachment_id = a.id)
          ORDER BY j.next_attempt_at ASC, j.id ASC
          LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(job_id, attachment_id, file_name, file_path, kegagalan)| RetryEntry {
                job_id,
                attachment_id,
                file_name,
                file_path,
                kegagalan,
            },
        )
        .collect())
}

/// Jadwalkan ulang **semua** job yang gagal dan sudah final, atas permintaan operator.
///
/// Setiap permintaan memberi tepat satu kesempatan lagi: bila percobaan itu gagal,
/// `finish_job_gagal` kembali menandainya final (hitungan kegagalan sudah melewati
/// batas). Tanpa aturan ini, tombol "coba lagi" akan membuat antrean berputar tanpa
/// henti pada berkas yang tidak akan pernah berhasil.
pub async fn jadwalkan_ulang_gagal(pool: &SqlitePool) -> Result<u64, DbError> {
    let hasil = sqlx::query(
        "UPDATE extraction_jobs
            SET next_attempt_at = datetime('now')
          WHERE status = 'failed'
            AND next_attempt_at IS NULL
            AND id IN (SELECT MAX(id) FROM extraction_jobs
                        WHERE status = 'failed' GROUP BY attachment_id)",
    )
    .execute(pool)
    .await?;
    Ok(hasil.rows_affected())
}

/// Ambil job (untuk polling progres di antarmuka).
pub async fn get_job(pool: &SqlitePool, job_id: i64) -> Result<Option<ExtractionJobRow>, DbError> {
    let row = sqlx::query_as::<_, ExtractionJobRow>("SELECT * FROM extraction_jobs WHERE id = ?1")
        .bind(job_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Catat koreksi operator (jejak audit: nilai mesin vs nilai final).
#[allow(clippy::too_many_arguments)] // satu baris tabel = satu argumen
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

/// Varian [`insert_audit`] yang menulis ke transaksi yang sudah dibuka, supaya
/// perubahan data dan jejak auditnya commit bersama (lihat
/// [`set_status_with_audit`] dan [`update_po_from_review_with_audit`]).
#[allow(clippy::too_many_arguments)] // satu baris tabel = satu argumen
async fn insert_audit_tx(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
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
    .execute(&mut **tx)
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

// ---------------------------------------------------------------------------
// Query untuk halaman web
// ---------------------------------------------------------------------------

/// Daftar PO dengan filter & paginasi (halaman `/po`).
///
/// Filter dibangun secara dinamis tetapi **tanpa menyisipkan nilai ke dalam SQL**:
/// semuanya memakai parameter terikat (`?n`), sehingga tidak ada celah SQL injection
/// dari input pengguna (status, kata kunci, tanggal).
pub async fn list_pos(pool: &SqlitePool, filter: &PoFilter) -> Result<Vec<PoListEntry>, DbError> {
    let mut sql = String::from("SELECT po.* FROM purchase_orders po");
    sql.push_str(&filter.where_clause());
    // Mendesak selalu di atas, berapa pun tanggalnya: itulah inti fitur prioritas.
    // Urutan kedua tetap tanggal terbaru supaya antrean normal tidak berubah perilakunya.
    sql.push_str(
        " ORDER BY (po.priority = 'urgent') DESC, po.po_date DESC, po.id DESC LIMIT ? OFFSET ?",
    );

    // sqlx 0.9 hanya menerima SQL literal (`&'static str`) kecuali dibungkus `AssertSqlSafe`.
    // Aman di sini: `where_clause()` hanya menyisipkan fragmen tetap dari kode — setiap
    // nilai dari pengguna tetap di-bind sebagai parameter (`?n`), tidak pernah disisipkan.
    let mut q = sqlx::query_as::<_, PurchaseOrderRow>(sqlx::AssertSqlSafe(sql.as_str()));
    if let Some(status) = &filter.status {
        q = q.bind(status);
    }
    if let Some(search) = &filter.search {
        q = q.bind(format!("%{search}%"));
    }
    if let Some(from) = &filter.date_from {
        q = q.bind(from);
    }
    if let Some(to) = &filter.date_to {
        q = q.bind(to);
    }
    if let Some(p) = filter.priority {
        q = q.bind(p.as_str());
    }
    q = q.bind(filter.limit).bind(filter.offset);

    let rows = q.fetch_all(pool).await?;

    let peta = peta_nama_supplier(pool).await?;
    Ok(rows
        .into_iter()
        .map(|po| {
            let supplier_name = nama_supplier(&peta, po.supplier_id);
            PoListEntry { po, supplier_name }
        })
        .collect())
}

/// Filter daftar PO.
#[derive(Debug, Clone, Default)]
pub struct PoFilter {
    pub status: Option<String>,
    pub search: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    /// `Some(Priority::Urgent)` → hanya dokumen mendesak.
    pub priority: Option<po_core::Priority>,
    pub limit: i64,
    pub offset: i64,
}

impl PoFilter {
    /// Kondisi `WHERE` yang dipakai **bersama** oleh `list_pos` dan `count_pos`.
    ///
    /// Dulu keduanya menyusun kondisi sendiri-sendiri; begitu satu filter ditambahkan di
    /// satu tempat saja, jumlah baris tidak lagi cocok dengan isi halaman dan paginasi
    /// menampilkan halaman kosong di ujung. Sekarang hanya ada satu sumber.
    fn conditions(&self) -> Vec<&'static str> {
        let mut c = Vec::new();
        if self.status.is_some() {
            c.push("po.status = ?");
        }
        if self.search.is_some() {
            c.push("po.po_number LIKE ?");
        }
        if self.date_from.is_some() {
            c.push("po.po_date >= ?");
        }
        if self.date_to.is_some() {
            c.push("po.po_date <= ?");
        }
        if self.priority.is_some() {
            c.push("po.priority = ?");
        }
        c
    }

    fn where_clause(&self) -> String {
        let c = self.conditions();
        if c.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", c.join(" AND "))
        }
    }
}

/// Batas halaman tertinggi yang dilayani.
///
/// `page` datang langsung dari kueri string (`/po?page=...`), jadi nilainya milik
/// pengguna. Tanpa batas, `page = 9.2e18` membuat `(page - 1) * per_page` meluap: di build
/// debug itu **panic** dan request berakhir 500; di build release hasilnya negatif dan
/// SQLite mengabaikannya sehingga pengguna melihat halaman pertama sambil diberi tahu
/// "halaman 9.2e18 dari 10". Keduanya salah, dan keduanya bisa dipicu siapa pun yang
/// sudah login.
pub const MAX_PAGE: i64 = 100_000;

impl PoFilter {
    pub fn page(page: i64, per_page: i64) -> Self {
        let page = page.clamp(1, MAX_PAGE);
        let per_page = per_page.max(1);
        PoFilter {
            limit: per_page,
            // `saturating_mul` sebagai lapis kedua: MAX_PAGE * per_page tetap jauh di bawah
            // i64::MAX, tetapi angka `per_page` juga berasal dari kueri di JSON API.
            offset: (page - 1).saturating_mul(per_page),
            ..Default::default()
        }
    }
}

/// Hitung jumlah PO yang cocok dengan filter (untuk paginasi).
pub async fn count_pos(pool: &SqlitePool, filter: &PoFilter) -> Result<i64, DbError> {
    let mut sql = String::from("SELECT COUNT(*) FROM purchase_orders po");
    sql.push_str(&filter.where_clause());

    // Lihat catatan pada `list_pos`: fragmen SQL berasal dari kode, nilai di-bind.
    let mut q = sqlx::query_as::<_, (i64,)>(sqlx::AssertSqlSafe(sql.as_str()));
    if let Some(status) = &filter.status {
        q = q.bind(status);
    }
    if let Some(search) = &filter.search {
        q = q.bind(format!("%{search}%"));
    }
    if let Some(from) = &filter.date_from {
        q = q.bind(from);
    }
    if let Some(to) = &filter.date_to {
        q = q.bind(to);
    }
    if let Some(p) = filter.priority {
        q = q.bind(p.as_str());
    }
    Ok(q.fetch_one(pool).await?.0)
}

/// Ambil semua field hasil ekstraksi untuk satu job (halaman review).
pub async fn fields_of_job(
    pool: &SqlitePool,
    job_id: i64,
) -> Result<Vec<ExtractionFieldRow>, DbError> {
    let rows = sqlx::query_as::<_, ExtractionFieldRow>(
        "SELECT * FROM extraction_fields WHERE job_id = ?1 ORDER BY id",
    )
    .bind(job_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Job terbaru untuk sebuah attachment (dipakai saat PO belum punya `job_id` langsung).
pub async fn latest_job_for_file(
    pool: &SqlitePool,
    file_path: &str,
) -> Result<Option<ExtractionJobRow>, DbError> {
    let row = sqlx::query_as::<_, ExtractionJobRow>(
        "SELECT j.* FROM extraction_jobs j
           JOIN attachments a ON a.id = j.attachment_id
          WHERE a.file_path = ?1
          ORDER BY j.id DESC LIMIT 1",
    )
    .bind(file_path)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Job terbaru (untuk dashboard & halaman antrean).
pub async fn latest_jobs(pool: &SqlitePool, limit: i64) -> Result<Vec<ExtractionJobRow>, DbError> {
    let rows = sqlx::query_as::<_, ExtractionJobRow>(
        "SELECT * FROM extraction_jobs ORDER BY id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Lampiran unggahan yang **belum** pernah diekstraksi (antrean kerja).
///
/// Kriteria: belum ada satu pun job yang menunjuk lampiran ini. Job `queued` dibuat
/// `create_job` tepat saat ekstraksi dimulai, jadi begitu satu berkas diproses ia
/// otomatis keluar dari antrean. Diurutkan dari unggahan tertua — antrean yang adil.
/// Berkas unggahan yang belum pernah diekstraksi.
///
/// Definisi "belum" = **belum punya job**, dan itu hanya benar bila `create_job` memakai
/// ulang lampiran dengan hash yang sama (lihat komentarnya). Bila suatu saat ada jalur lain
/// yang membuat lampiran tanpa job, antrean ini akan memungutnya berulang-ulang — perilaku
/// yang pernah terjadi dan diuji lewat `daftar_po_menampilkan_antrean_yang_belum_diekstraksi`.
pub async fn pending_uploads(pool: &SqlitePool, limit: i64) -> Result<Vec<AttachmentRow>, DbError> {
    let rows = sqlx::query_as::<_, AttachmentRow>(
        "SELECT a.*
           FROM attachments a
          WHERE NOT EXISTS (
                SELECT 1 FROM extraction_jobs j WHERE j.attachment_id = a.id
          )
          ORDER BY a.id ASC
          LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Statistik untuk dashboard.
#[derive(Debug, Clone, Default)]
pub struct DashboardStats {
    pub total_po: i64,
    pub total_value: i64,
    pub needs_review: i64,
    pub auto_accepted: i64,
    pub approved: i64,
    pub failed_jobs: i64,
    pub mean_confidence: Option<f64>,
    pub audit_corrections: i64,
    pub audit_accepted: i64,
    /// PO bertanda mendesak yang menunggu tinjauan. Ditampilkan terpisah di dasbor:
    /// "12 menunggu tinjauan" tidak memberi tahu apakah ada yang harus didahulukan.
    pub urgent_waiting: i64,
}

/// Jumlah PO mendesak yang masih menunggu tinjauan — angka yang dipakai dasbor untuk
/// memutuskan apakah perlu peringatan. Dihitung terpisah dari `list_pos` karena dasbor
/// menampilkan **seluruh** antrean mendesak, bukan satu halaman.
/// Jumlah berkas yang sudah diunggah tetapi belum punya job ekstraksi.
///
/// Angka ini dipakai halaman daftar PO supaya "kok tidak muncul di daftar" bisa dibedakan
/// dari "worker-nya mati" — sebelumnya operator hanya punya tebakan.
pub async fn count_pending_uploads(pool: &SqlitePool) -> Result<i64, DbError> {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*)
           FROM attachments a
          WHERE NOT EXISTS (
                SELECT 1 FROM extraction_jobs j WHERE j.attachment_id = a.id
          )",
    )
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

pub async fn urgent_waiting(pool: &SqlitePool) -> Result<i64, DbError> {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM purchase_orders
         WHERE priority = 'urgent' AND status = 'needs_review'",
    )
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

pub async fn dashboard_stats(pool: &SqlitePool) -> Result<DashboardStats, DbError> {
    let counts = count_by_status(pool).await?;
    let urgent_waiting = urgent_waiting(pool).await?;
    let (total_po, total_value): (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(total_amount), 0) FROM purchase_orders")
            .fetch_one(pool)
            .await?;

    let (failed_jobs,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM extraction_jobs WHERE status = 'failed'")
            .fetch_one(pool)
            .await?;

    let mean_confidence: Option<f64> = sqlx::query_as::<_, (Option<f64>,)>(
        "SELECT AVG(overall_confidence) FROM extraction_jobs WHERE overall_confidence IS NOT NULL",
    )
    .fetch_one(pool)
    .await?
    .0;

    let (audit_corrections,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM audit_entries WHERE action = 'corrected'")
            .fetch_one(pool)
            .await?;
    let (audit_accepted,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM audit_entries WHERE action = 'accepted'")
            .fetch_one(pool)
            .await?;

    Ok(DashboardStats {
        total_po,
        total_value,
        needs_review: *counts.get("needs_review").unwrap_or(&0),
        auto_accepted: *counts.get("auto_accepted").unwrap_or(&0),
        approved: *counts.get("approved").unwrap_or(&0),
        failed_jobs,
        mean_confidence,
        audit_corrections,
        audit_accepted,
        urgent_waiting,
    })
}

/// Perbarui satu PO setelah koreksi operator (dipakai halaman review).
///
/// Mengembalikan daftar (field, nilai_lama, nilai_baru) yang benar-benar berubah, agar
/// pemanggil bisa mencatatnya ke `audit_entries` — jejak audit tidak boleh dibuat
/// berdasarkan tebakan, melainkan dari perbedaan yang nyata.
pub async fn update_po_from_review(
    pool: &SqlitePool,
    po_id: i64,
    patch: &PoPatch,
) -> Result<Vec<(String, String, String)>, DbError> {
    update_po_from_review_inner(pool, po_id, patch, None).await
}

/// Implementasi bersama [`update_po_from_review`] dan
/// [`update_po_from_review_with_audit`]. Bila `audit` terisi, satu baris audit per
/// perubahan nyata ditulis ke transaksi yang sama dengan patch, sebelum commit —
/// sehingga data dan jejaknya tidak pernah terpisah.
async fn update_po_from_review_inner(
    pool: &SqlitePool,
    po_id: i64,
    patch: &PoPatch,
    audit: Option<(Option<i64>, Option<i64>, &str)>,
) -> Result<Vec<(String, String, String)>, DbError> {
    let current = get_po(pool, po_id)
        .await?
        .ok_or_else(|| DbError::NotFound(format!("PO id {po_id}")))?;

    let mut changes: Vec<(String, String, String)> = Vec::new();
    let mut tx = crate::transaksi_tulis(pool).await?;

    // ------------------------------------------------------------------
    // Bagian 1 — kolom teks (header)
    // ------------------------------------------------------------------
    let mut set_clause: Vec<String> = Vec::new();
    let mut text_binds: Vec<String> = Vec::new();

    if let Some(v) = &patch.po_number {
        if *v != current.po_number {
            changes.push(("po_number".into(), current.po_number.clone(), v.clone()));
            set_clause.push("po_number = ?".into());
            text_binds.push(v.clone());
        }
    }
    if let Some(v) = &patch.po_date {
        if *v != current.po_date {
            changes.push(("po_date".into(), current.po_date.clone(), v.clone()));
            set_clause.push("po_date = ?".into());
            text_binds.push(v.clone());
        }
    }
    if let Some(v) = &patch.payment_terms {
        let old = current.payment_terms.clone().unwrap_or_default();
        if *v != old {
            changes.push(("payment_terms".into(), old, v.clone()));
            set_clause.push("payment_terms = ?".into());
            text_binds.push(v.clone());
        }
    }
    if let Some(v) = &patch.notes {
        let old = current.notes.clone().unwrap_or_default();
        if *v != old {
            changes.push(("notes".into(), old, v.clone()));
            set_clause.push("notes = ?".into());
            text_binds.push(v.clone());
        }
    }
    if let Some(v) = patch.priority {
        let old = po_core::Priority::from_db_lenient(Some(current.priority.as_str()));
        if v != old {
            // Dua kolom sekaligus: nilainya **dan** asal-usulnya. Mengubah prioritas
            // tanpa memperbarui sumbernya akan membuat baris lama tetap mengaku
            // "terbaca dari dokumen" padahal manusia yang menetapkannya.
            changes.push(("priority".into(), old.to_string(), v.to_string()));
            set_clause.push("priority = ?".into());
            text_binds.push(v.as_str().to_string());
            set_clause.push("priority_source = ?".into());
            text_binds.push("manual".to_string());
        }
    }

    if !set_clause.is_empty() {
        set_clause.push("updated_at = datetime('now')".into());
        let sql = format!(
            "UPDATE purchase_orders SET {} WHERE id = ?",
            set_clause.join(", ")
        );
        // Nama kolom di `set_clause` berasal dari kode ini saja; nilainya di-bind.
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
        for b in &text_binds {
            q = q.bind(b.clone());
        }
        q.bind(po_id)
            .execute(&mut *tx)
            .await
            .map_err(map_constraint)?;
    }

    // ------------------------------------------------------------------
    // Bagian 2 — kolom nominal
    //
    // Ditulis satu per satu (bukan perulangan dengan `Vec<String>`) supaya nilai uang
    // tetap di-bind sebagai **i64**. Kalau semua nilai dijadikan teks lewat satu wadah,
    // SQLite tetap menyimpannya sebagai INTEGER karena afinitas kolom, tetapi tipe
    // Rust-nya menjadi tidak jujur — dan itu sumber bug yang sulit dilacak.
    // ------------------------------------------------------------------
    // Closure **tidak bisa** berisi `await` — ia bukan blok async. Sebelumnya `.await` ada
    // di dalam closure ini sehingga crate tidak dapat dikompilasi sama sekali. Perilakunya
    // dipindahkan ke fungsi async terpisah (argumen eksplisit: `tx` + `po_id`).
    async fn update_money(
        tx: &mut sqlx::Transaction<'_, Sqlite>,
        po_id: i64,
        column: &str,
        new: Option<i64>,
        old: i64,
        changes: &mut Vec<(String, String, String)>,
    ) -> Result<(), DbError> {
        let Some(new) = new else { return Ok(()) };
        if new == old {
            return Ok(());
        }
        changes.push((column.to_string(), old.to_string(), new.to_string()));
        let sql = format!(
            "UPDATE purchase_orders SET {column} = ?1, updated_at = datetime('now') WHERE id = ?2"
        );
        // `column` hanya pernah dipanggil dengan literal tetap ("subtotal", "tax_amount", …).
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(new)
            .bind(po_id)
            .execute(&mut **tx)
            .await
            .map_err(map_constraint)?;
        Ok(())
    }

    update_money(
        &mut tx,
        po_id,
        "subtotal",
        patch.subtotal,
        current.subtotal,
        &mut changes,
    )
    .await?;
    update_money(
        &mut tx,
        po_id,
        "tax_amount",
        patch.tax_amount,
        current.tax_amount,
        &mut changes,
    )
    .await?;
    update_money(
        &mut tx,
        po_id,
        "shipping",
        patch.shipping,
        current.shipping,
        &mut changes,
    )
    .await?;
    update_money(
        &mut tx,
        po_id,
        "discount",
        patch.discount,
        current.discount,
        &mut changes,
    )
    .await?;
    update_money(
        &mut tx,
        po_id,
        "total_amount",
        patch.total_amount,
        current.total_amount,
        &mut changes,
    )
    .await?;

    // Item: hanya harga/qty yang bisa dikoreksi (deskripsi dibiarkan, karena
    // perubahan deskripsi lebih baik lewat alur tambah/hapus item pada Fase C lanjutan).
    for item_patch in &patch.items {
        let old = sqlx::query_as::<_, (f64, i64, i64)>(
            "SELECT qty, unit_price, line_total FROM po_items WHERE id = ?1 AND po_id = ?2",
        )
        .bind(item_patch.id)
        .bind(po_id)
        .fetch_optional(&mut *tx)
        .await?;

        let Some((old_qty, old_price, old_total)) = old else {
            continue; // item bukan milik PO ini: abaikan, jangan sampai lintas PO
        };

        if let Some(qty) = item_patch.qty {
            if (qty - old_qty).abs() > f64::EPSILON {
                changes.push((
                    format!("items[{}].qty", item_patch.id),
                    old_qty.to_string(),
                    qty.to_string(),
                ));
                sqlx::query("UPDATE po_items SET qty = ?1 WHERE id = ?2")
                    .bind(qty)
                    .bind(item_patch.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        if let Some(price) = item_patch.unit_price {
            if price != old_price {
                changes.push((
                    format!("items[{}].unit_price", item_patch.id),
                    old_price.to_string(),
                    price.to_string(),
                ));
                sqlx::query("UPDATE po_items SET unit_price = ?1 WHERE id = ?2")
                    .bind(price)
                    .bind(item_patch.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        if let Some(total) = item_patch.line_total {
            if total != old_total {
                changes.push((
                    format!("items[{}].line_total", item_patch.id),
                    old_total.to_string(),
                    total.to_string(),
                ));
                sqlx::query("UPDATE po_items SET line_total = ?1 WHERE id = ?2")
                    .bind(total)
                    .bind(item_patch.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }

    // Jejak audit ditulis di dalam transaksi yang sama: gagal di sini membatalkan
    // patch juga, sehingga tidak ada koreksi tanpa jejak.
    if let Some((job_id, user_id, action)) = audit {
        for (field, old, new) in &changes {
            insert_audit_tx(
                &mut tx,
                job_id,
                Some(po_id),
                user_id,
                field,
                Some(old.as_str()),
                Some(new.as_str()),
                action,
            )
            .await?;
        }
    }

    tx.commit().await?;
    Ok(changes)
}

/// Terapkan patch review **dan** tulis jejak auditnya dalam satu transaksi.
///
/// Alasan yang sama seperti [`set_status_with_audit`]: koreksi operator tanpa jejak
/// audit tidak dapat dipakai menghitung akurasi final untuk BAB 5. Versi sebelumnya
/// meng-commit patch dulu lalu menulis audit per-field lewat koneksi terpisah —
/// kegagalan di tengah jalan meninggalkan data yang sudah berubah tanpa jejak.
/// Di sini satu baris audit per perubahan nyata ditulis ke transaksi yang sama
/// sebelum commit; `changes` yang dikembalikan tetap sama seperti
/// [`update_po_from_review`].
pub async fn update_po_from_review_with_audit(
    pool: &SqlitePool,
    po_id: i64,
    patch: &PoPatch,
    job_id: Option<i64>,
    user_id: Option<i64>,
    action: &str,
) -> Result<Vec<(String, String, String)>, DbError> {
    update_po_from_review_inner(pool, po_id, patch, Some((job_id, user_id, action))).await
}

/// Perubahan yang diajukan operator pada halaman review.
#[derive(Debug, Clone, Default)]
pub struct PoPatch {
    pub po_number: Option<String>,
    /// Prioritas hasil tindakan manusia di halaman tinjauan. Bila diisi, asal-usulnya
    /// selalu dicatat sebagai `manual` — operator yang memutuskan, bukan mesin.
    pub priority: Option<po_core::Priority>,
    pub po_date: Option<String>,
    pub payment_terms: Option<String>,
    pub notes: Option<String>,
    pub subtotal: Option<i64>,
    pub tax_amount: Option<i64>,
    pub shipping: Option<i64>,
    pub discount: Option<i64>,
    pub total_amount: Option<i64>,
    pub items: Vec<ItemPatch>,
}

#[derive(Debug, Clone)]
pub struct ItemPatch {
    pub id: i64,
    pub qty: Option<f64>,
    pub unit_price: Option<i64>,
    pub line_total: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halaman_raksasa_tidak_meluap() {
        // Nilai ini pernah membuat `(page - 1) * per_page` meluap → panic di build debug.
        let f = PoFilter::page(i64::MAX, 20);
        assert_eq!(
            f.offset,
            (MAX_PAGE - 1) * 20,
            "halaman dibatasi, bukan meluap"
        );

        let f = PoFilter::page(1, i64::MAX);
        assert_eq!(f.limit, i64::MAX);
        assert_eq!(f.offset, 0, "halaman pertama selalu offset 0");
    }

    #[test]
    fn halaman_nol_atau_negatif_diperlakukan_sebagai_halaman_pertama() {
        assert_eq!(PoFilter::page(0, 20).offset, 0);
        assert_eq!(PoFilter::page(-5, 20).offset, 0);
    }

    #[test]
    fn nama_supplier_diambil_dari_peta_tanpa_query_tambahan() {
        let mut peta = HashMap::new();
        peta.insert(7i64, "CV Mitra Listrik".to_string());
        assert_eq!(
            nama_supplier(&peta, Some(7)).as_deref(),
            Some("CV Mitra Listrik")
        );
        // Supplier yang tidak ada di peta / PO tanpa supplier → None, bukan galat.
        assert_eq!(nama_supplier(&peta, Some(99)), None);
        assert_eq!(nama_supplier(&peta, None), None);
    }

    /// Regresi N+1: dua PO dengan supplier berbeda harus mendapat nama masing-masing
    /// dari satu pemuatan peta. Uji ini gagal bila `list_pos` kembali menanyakan nama
    /// per baris dan salah memetakan id.
    #[tokio::test]
    async fn daftar_po_memetakan_nama_supplier_untuk_setiap_baris() {
        let pool = crate::connect_memory().await.expect("db memori");
        sqlx::query(
            "INSERT INTO suppliers (name, name_norm) VALUES ('CV Alfa', 'cv alfa'), ('PT Beta', 'pt beta')",
        )
        .execute(&pool)
        .await
        .expect("supplier");
        sqlx::query(
            "INSERT INTO purchase_orders (po_number, po_date, supplier_id, status)
             VALUES ('PO-A', '2026-01-01', 1, 'approved'),
                    ('PO-B', '2026-01-02', 2, 'draft'),
                    ('PO-C', '2026-01-03', NULL, 'draft')",
        )
        .execute(&pool)
        .await
        .expect("PO");

        let baris = list_pos(&pool, &PoFilter::page(1, 10))
            .await
            .expect("daftar");
        let cari = |nomor: &str| {
            baris
                .iter()
                .find(|b| b.po.po_number == nomor)
                .unwrap_or_else(|| panic!("{nomor} tidak ada di daftar"))
        };
        assert_eq!(cari("PO-A").supplier_name.as_deref(), Some("CV Alfa"));
        assert_eq!(cari("PO-B").supplier_name.as_deref(), Some("PT Beta"));
        assert_eq!(
            cari("PO-C").supplier_name,
            None,
            "PO tanpa supplier tetap None"
        );

        // Jalur kedua (`list_recent`) memakai peta yang sama; pastikan tidak menyimpang.
        let terbaru = list_recent(&pool, 10).await.expect("terbaru");
        assert_eq!(terbaru.len(), 3);
        let b = terbaru
            .iter()
            .find(|b| b.po.po_number == "PO-B")
            .expect("PO-B di daftar terbaru");
        assert_eq!(b.supplier_name.as_deref(), Some("PT Beta"));
    }

    #[test]
    fn per_page_nol_tidak_menghasilkan_limit_nol() {
        // `LIMIT 0` akan mengembalikan daftar kosong yang terlihat seperti "tidak ada data".
        assert_eq!(PoFilter::page(1, 0).limit, 1);
    }

    // ------------------------------------------------------- percobaan ulang job

    /// Satu lampiran + satu job `queued`. Mengembalikan id job.
    async fn siapkan_job(pool: &SqlitePool) -> i64 {
        sqlx::query(
            "INSERT INTO attachments (file_path, file_name, mime_type, size_bytes, sha256)
             VALUES ('uji.pdf', 'uji.pdf', 'application/pdf', 10, 'sha-uji')",
        )
        .execute(pool)
        .await
        .expect("lampiran");
        sqlx::query("INSERT INTO extraction_jobs (attachment_id) VALUES (1)")
            .execute(pool)
            .await
            .expect("job")
            .last_insert_rowid()
    }

    async fn job_baru(pool: &SqlitePool) -> i64 {
        sqlx::query("INSERT INTO extraction_jobs (attachment_id) VALUES (1)")
            .execute(pool)
            .await
            .expect("job")
            .last_insert_rowid()
    }

    async fn next_attempt(pool: &SqlitePool, job: i64) -> Option<String> {
        let (n,): (Option<String>,) =
            sqlx::query_as("SELECT next_attempt_at FROM extraction_jobs WHERE id = ?1")
                .bind(job)
                .fetch_one(pool)
                .await
                .expect("baca next_attempt_at");
        n
    }

    /// Kegagalan sesaat harus dijadwalkan, tetapi **belum** dipungut sebelum jedanya tiba.
    #[tokio::test]
    async fn kegagalan_sesaat_dijadwalkan_setelah_jeda() {
        let pool = crate::connect_memory().await.expect("db memori");
        let job = siapkan_job(&pool).await;

        let akan_ulang = finish_job_gagal(&pool, job, "LLM: 503 service unavailable", true)
            .await
            .expect("tandai gagal");
        assert!(akan_ulang, "kegagalan pertama harus dijadwalkan ulang");
        assert!(
            next_attempt(&pool, job).await.is_some(),
            "next_attempt_at harus terisi"
        );
        assert!(
            perlu_dicoba_ulang(&pool, 10)
                .await
                .expect("antrean")
                .is_empty(),
            "jeda belum lewat: job tidak boleh langsung dipungut"
        );

        // Simulasi jeda lewat, tanpa menunggu 30 detik sungguhan.
        sqlx::query(
            "UPDATE extraction_jobs SET next_attempt_at = datetime('now', '-1 second') WHERE id = ?1",
        )
        .bind(job)
        .execute(&pool)
        .await
        .expect("majukan jadwal");

        let mau = perlu_dicoba_ulang(&pool, 10).await.expect("antrean");
        assert_eq!(mau.len(), 1, "satu lampiran menunggu percobaan ulang");
        assert_eq!(mau[0].job_id, job);
        assert_eq!(mau[0].kegagalan, 1);
    }

    /// Setelah tiga kegagalan, percobaan otomatis berhenti — kalau tidak, berkas yang
    /// memang tidak bisa diproses akan memutar antrean selamanya.
    #[tokio::test]
    async fn kegagalan_ketiga_menjadi_final() {
        let pool = crate::connect_memory().await.expect("db memori");
        let j1 = siapkan_job(&pool).await;
        assert!(finish_job_gagal(&pool, j1, "gagal 1", true)
            .await
            .expect("g1"));

        let j2 = job_baru(&pool).await;
        assert!(finish_job_gagal(&pool, j2, "gagal 2", true)
            .await
            .expect("g2"));

        let j3 = job_baru(&pool).await;
        let akan_ulang = finish_job_gagal(&pool, j3, "gagal 3", true)
            .await
            .expect("g3");
        assert!(!akan_ulang, "kegagalan ketiga harus final");
        assert_eq!(
            next_attempt(&pool, j3).await,
            None,
            "job final tidak punya jadwal ulang"
        );
    }

    /// Kegagalan yang pasti berulang (berkas terenkripsi, teks terlalu pendek) tidak
    /// dijadwalkan sama sekali, walau baru gagal sekali.
    #[tokio::test]
    async fn kegagalan_permanen_tidak_dijadwalkan() {
        let pool = crate::connect_memory().await.expect("db memori");
        let job = siapkan_job(&pool).await;
        let akan_ulang = finish_job_gagal(&pool, job, "PDF terenkripsi", false)
            .await
            .expect("tandai gagal");
        assert!(!akan_ulang);
        assert_eq!(next_attempt(&pool, job).await, None);
        assert!(perlu_dicoba_ulang(&pool, 10)
            .await
            .expect("antrean")
            .is_empty());
    }

    /// Perintah operator memberi tepat satu kesempatan lagi; bila gagal, final lagi.
    #[tokio::test]
    async fn jadwalkan_ulang_manual_memberi_satu_kesempatan() {
        let pool = crate::connect_memory().await.expect("db memori");
        let j1 = siapkan_job(&pool).await;
        assert!(finish_job_gagal(&pool, j1, "gagal 1", true)
            .await
            .expect("g1"));
        let j2 = job_baru(&pool).await;
        assert!(finish_job_gagal(&pool, j2, "gagal 2", true)
            .await
            .expect("g2"));
        let j3 = job_baru(&pool).await;
        assert!(
            !finish_job_gagal(&pool, j3, "gagal 3", true)
                .await
                .expect("g3"),
            "tiga kegagalan membuat job final"
        );

        // Operator minta satu kesempatan lagi.
        let n = jadwalkan_ulang_gagal(&pool).await.expect("jadwalkan");
        assert_eq!(n, 1);
        assert_eq!(
            perlu_dicoba_ulang(&pool, 10).await.expect("antrean").len(),
            1
        );

        // Percobaan itu juga gagal → final lagi, bukan rantai percobaan baru.
        let j4 = job_baru(&pool).await;
        assert!(
            !finish_job_gagal(&pool, j4, "masih gagal", true)
                .await
                .expect("gagal lagi"),
            "kesempatan tambahan hanya satu kali"
        );
        assert!(perlu_dicoba_ulang(&pool, 10)
            .await
            .expect("antrean")
            .is_empty());
    }

    /// Job lama yang gagal tidak boleh menghidupkan antrean bila percobaan berikutnya
    /// sudah berhasil: yang menentukan adalah job **terakhir** per lampiran.
    #[tokio::test]
    async fn job_terakhir_yang_menentukan_antrean() {
        let pool = crate::connect_memory().await.expect("db memori");
        let lama = siapkan_job(&pool).await;
        assert!(finish_job_gagal(&pool, lama, "gagal", true)
            .await
            .expect("gagal"));
        sqlx::query("UPDATE extraction_jobs SET next_attempt_at = datetime('now', '-1 minute') WHERE id = ?1")
            .bind(lama)
            .execute(&pool)
            .await
            .expect("majukan jadwal");

        let baru = job_baru(&pool).await;
        sqlx::query("UPDATE extraction_jobs SET status = 'needs_review' WHERE id = ?1")
            .bind(baru)
            .execute(&pool)
            .await
            .expect("job baru sukses");

        assert!(
            perlu_dicoba_ulang(&pool, 10)
                .await
                .expect("antrean")
                .is_empty(),
            "job gagal lama tidak boleh dipungut setelah job terakhir berhasil"
        );
    }
}
