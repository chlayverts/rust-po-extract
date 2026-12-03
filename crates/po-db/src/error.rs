use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("kesalahan database: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("kesalahan migrasi: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),

    #[error("konfigurasi tidak valid: {0}")]
    Config(String),

    #[error("data tidak ditemukan: {0}")]
    NotFound(String),

    #[error("pelanggaran aturan data: {0}")]
    Constraint(String),
}
