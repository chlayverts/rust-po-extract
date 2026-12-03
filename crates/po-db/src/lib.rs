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
    let options = SqliteConnectOptions::from_str(database_url)
        .map_err(|e| DbError::Config(format!("DATABASE_URL tidak valid: {e}")))?
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(10));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    tracing::debug!(url = database_url, "koneksi database terbuka");
    Ok(pool)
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
