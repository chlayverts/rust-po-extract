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
    // Database yang dibangun dari `db/schema.sql` (`make db`, jalur Python) berisi seluruh
    // tabel tetapi **tidak** punya `_sqlx_migrations`. Tanpa pemeriksaan ini, `sqlx`
    // menganggap database kosong lalu mencoba menjalankan `0001_init.sql` di atas tabel
    // yang sudah ada; galatnya berbunyi "table users already exists" dan tidak menunjuk
    // penyebabnya. Gejalanya mudah tertukar dengan skema rusak, padahal cukup dihapus
    // sekali dan dibangun ulang lewat migrasi (`make db-reset`).
    if tanpa_catatan_migrasi(pool).await? {
        return Err(DbError::Config(
            "database ini berisi skema tetapi bukan hasil migrasi (kemungkinan dibangun \
             dengan `make db` / db/schema.sql). Jalankan `make db-reset` (atau hapus \
             db/app.db) lalu ulangi perintah ini supaya migrasi berjalan dari nol."
                .to_string(),
        ));
    }

    sqlx::migrate!("../../migrations").run(pool).await?;
    tracing::info!("migrasi database selesai");
    Ok(())
}

/// Apakah ini database berskema-lengkap yang belum pernah mencatat migrasi?
///
/// Dipisah agar dapat diuji: ia hanya membaca `sqlite_master`, tidak mengubah apa pun.
pub async fn tanpa_catatan_migrasi(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(!ada_tabel(pool, "_sqlx_migrations").await? && ada_tabel(pool, "users").await?)
}

/// Apakah tabel dengan nama tertentu ada di database.
pub async fn ada_tabel(pool: &SqlitePool, nama: &str) -> Result<bool, DbError> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .bind(nama)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// Jalankan DDL `db/schema.sql` apa adanya (idempoten: pakai `IF NOT EXISTS`).
///
/// Disediakan untuk keperluan demonstrasi dan pengujian cepat.
pub async fn run_schema(pool: &SqlitePool, sql: &str) -> Result<(), DbError> {
    // `sql` adalah isi `db/schema.sql` (berkas milik repo), bukan input pengguna.
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Database baru: belum ada tabel apa pun → migrasi boleh (dan harus) berjalan.
    #[tokio::test]
    async fn database_baru_bukan_skema_tanpa_catatan() {
        let pool = crate::connect_memory().await.expect("db memori");
        // `connect_memory` sudah menjalankan migrasi; catatannya ada.
        assert!(!tanpa_catatan_migrasi(&pool).await.expect("periksa"));
        assert!(ada_tabel(&pool, "_sqlx_migrations")
            .await
            .expect("cek tabel"));
        assert!(ada_tabel(&pool, "users").await.expect("cek tabel"));
    }

    /// Tiruan `make db`: skema lengkap tanpa `_sqlx_migrations`. Inilah kondisi yang
    /// dulu berujung pada galat "table users already exists" yang membingungkan.
    #[tokio::test]
    async fn skema_dari_schema_sql_dikenali_sebagai_tanpa_catatan_migrasi() {
        let pool = crate::connect_memory().await.expect("db memori");
        sqlx::query("DROP TABLE _sqlx_migrations")
            .execute(&pool)
            .await
            .expect("hapus catatan migrasi");
        assert!(
            tanpa_catatan_migrasi(&pool).await.expect("periksa"),
            "skema tanpa catatan migrasi harus terdeteksi"
        );
    }

    #[tokio::test]
    async fn tabel_yang_tidak_ada_dilaporkan_false() {
        let pool = crate::connect_memory().await.expect("db memori");
        assert!(!ada_tabel(&pool, "tabel_yang_tidak_pernah_ada")
            .await
            .expect("cek tabel"));
    }
}
