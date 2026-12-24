//! # po-db
//!
//! Satu-satunya lapisan yang boleh berbicara dengan database.
//!
//! Aturan yang dipegang di sini:
//! 1. **Nominal uang selalu INTEGER** (i64) — tidak ada `REAL` untuk uang, karena SQLite
//!    menyimpan `REAL` sebagai float dan rekonsiliasi PO bisa meleset.
//! 2. **Semua penulisan PO memakai transaksi** — header dan item harus masuk bersama,
//!    atau tidak sama sekali.
//! 3. **Tidak ada `unwrap()`** pada query yang bergantung pada input pengguna.
#![forbid(unsafe_code)]

pub mod error;
pub mod migrate;
pub mod models;
pub mod repo;

pub use error::DbError;
pub use migrate::run_migrations;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::str::FromStr;

/// URL database default bila `DATABASE_URL` tidak diset.
pub const DEFAULT_URL: &str = "sqlite://db/app.db";

/// Buka pool koneksi. File database dibuat otomatis bila belum ada.
pub async fn connect(database_url: &str) -> Result<SqlitePool, DbError> {
    // `create_if_missing` penting untuk pengalaman pertama kali menjalankan aplikasi
    // di laptop dosen/penguji: tanpa ini, `sqlite://db/app.db` gagal karena file tidak ada.
    //
    // **WAL**: server web dan worker `extract-queue` membuka file database yang sama
    // (docs/12). Dengan jurnal `delete` bawaan, penulis mengunci seluruh pembaca, dan
    // worker yang menyimpan PO selama satu request web membuat halaman itu menunggu —
    // atau gagal `SQLITE_BUSY` bila melewati `busy_timeout`. WAL memisahkan pembaca dari
    // penulis, dan `synchronous=NORMAL` tetap aman untuk WAL (commit tidak kehilangan
    // data pada crash proses; hanya crash listrik yang bisa membuang transaksi terakhir).
    let options = SqliteConnectOptions::from_str(database_url)
        .map_err(|e| DbError::Config(format!("DATABASE_URL tidak valid: {e}")))?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
        .busy_timeout(std::time::Duration::from_secs(10));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    tracing::debug!(url = database_url, "koneksi database terbuka");
    Ok(pool)
}

/// Mulai transaksi **tulis** dengan `BEGIN IMMEDIATE`.
///
/// `pool.begin()` memakai `BEGIN DEFERRED`. Selama transaksi itu hanya membaca, ia
/// memegang snapshot baca; begitu ia ingin menulis, SQLite harus menaikkannya ke kunci
/// tulis — dan pada saat itu SQLite mengembalikan `SQLITE_BUSY` **seketika**.
/// `busy_timeout` tidak berlaku untuk kenaikan kunci, hanya untuk menunggu kunci di
/// awal pernyataan tulis.
///
/// Ini bukan teori. `tests/konkurensi.rs` menjalankan bentuk `repo::create_job`
/// (`BEGIN` → `SELECT` → `INSERT`) dari dua penulis bersamaan: **41 dari 80 transaksi
/// gagal** dengan `database is locked` sebelum perubahan ini. `BEGIN IMMEDIATE`
/// mengambil kunci tulis di awal, sehingga penulis kedua menunggu (sampai 10 detik)
/// alih-alih gagal, dan bentuk transaksinya tetap utuh.
pub async fn transaksi_tulis(
    pool: &SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, DbError> {
    Ok(pool.begin_with("BEGIN IMMEDIATE").await?)
}

/// Buka database di memori (untuk unit test).
pub async fn connect_memory() -> Result<SqlitePool, DbError> {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")
        .map_err(|e| DbError::Config(e.to_string()))?
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    migrate::run_migrations(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Server web dan worker berbagi satu file database. Dengan jurnal `delete`
    /// (bawaan SQLite), penulis mengunci pembaca sehingga request web bisa gagal
    /// `SQLITE_BUSY` saat worker menyimpan PO. Regression: `connect()` wajib
    /// mengaktifkan WAL.
    #[tokio::test]
    async fn koneksi_file_memakai_wal() {
        let dir = std::env::temp_dir().join(format!("po-db-wal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("direktori uji");
        let path = dir.join("uji.db");
        let url = format!("sqlite://{}", path.display());

        let pool = connect(&url).await.expect("koneksi file");
        let (mode,): (String,) = sqlx::query_as("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await
            .expect("baca journal_mode");
        assert_eq!(mode.to_lowercase(), "wal", "jurnal harus WAL, dapat {mode}");

        let (sync,): (i64,) = sqlx::query_as("PRAGMA synchronous")
            .fetch_one(&pool)
            .await
            .expect("baca synchronous");
        assert_eq!(sync, 1, "synchronous NORMAL (1) aman untuk WAL");

        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
