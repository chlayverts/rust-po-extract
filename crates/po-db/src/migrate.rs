//! Migrasi skema.
//!
//! Dua jalur sengaja disediakan:
//! - [`run_migrations`] memakai embedded migrator `sqlx::migrate!` (cara produksi;
//!   menjalankan `migrations/*.sql` dan mencatatnya di tabel `_sqlx_migrations`).
//! - [`run_schema`] menjalankan `db/schema.sql` mentah (cara cepat saat pengembangan
//!   awal, atau ketika mahasiswa ingin menunjukkan DDL di BAB 4).
//!
//! Keduanya harus menghasilkan struktur yang sama — lihat `make check-schema`.

use sqlx::SqlitePool;

use crate::error::DbError;

/// Jalankan semua migrasi yang belum diterapkan.
pub async fn run_migrations(pool: &SqlitePool) -> Result<(), DbError> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    tracing::info!("migrasi database selesai");
    Ok(())
}

/// Jalankan DDL `db/schema.sql` apa adanya (idempoten: pakai `IF NOT EXISTS`).
///
/// Disediakan untuk keperluan demonstrasi dan pengujian cepat.
pub async fn run_schema(pool: &SqlitePool, sql: &str) -> Result<(), DbError> {
    // `sql` adalah isi `db/schema.sql` (berkas milik repo), bukan input pengguna.
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(pool).await?;
    Ok(())
}

/// Daftar tabel yang seharusnya ada setelah migrasi — dipakai pemeriksaan kesehatan.
pub const EXPECTED_TABLES: [&str; 10] = [
    "users",
    "sessions",
    "suppliers",
    "purchase_orders",
    "po_items",
    "attachments",
    "extraction_jobs",
    "extraction_fields",
    "audit_entries",
    "app_settings",
];

/// Verifikasi bahwa semua tabel ada. Mengembalikan daftar tabel yang hilang.
pub async fn verify_schema(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(pool)
            .await?;
    let existing: Vec<String> = rows.into_iter().map(|r| r.0).collect();
    Ok(EXPECTED_TABLES
        .iter()
        .filter(|t| !existing.iter().any(|e| e == *t))
        .map(|t| t.to_string())
        .collect())
}
