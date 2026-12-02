//! Definisi perintah CLI dan perintah pelaporan.

use anyhow::Result;
use clap::{Parser, Subcommand};
use sqlx::SqlitePool;

#[derive(Parser, Debug)]
#[command(
    name = "po-app",
    version,
    about = "Sistem administrasi pengadaan dengan ekstraksi Purchase Order (LLM + OCR)",
    long_about = "Perkakas penyiapan dan pemeriksaan sistem.\n\
                  Lapisan web (Axum + Leptos) dibangun pada Fase C — lihat docs/05 §3."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,

    /// Level log untuk crate aplikasi (trace|debug|info|warn|error).
    #[arg(long, global = true, default_value = "info")]
    pub log_level: String,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Jalankan migrasi database.
    Migrate,
    /// Muat data contoh dari db/seed.sql.
    Seed,
    /// Muat dataset sintetis dari data/synthetic/seed.sql.
    SeedSynthetic,
    /// Verifikasi skema dan hitung isi tabel.
    Check,
    /// Tampilkan ringkasan PO per status.
    Status,
    /// Jalankan server web (Axum + Leptos). Tersedia pada Fase C.
    Serve,
}

/// Hitung jumlah baris tiap tabel utama (bukti bahwa seed berhasil).
pub async fn print_counts(pool: &SqlitePool) -> Result<()> {
    let tables = [
        "users",
        "suppliers",
        "purchase_orders",
        "po_items",
        "extraction_jobs",
        "extraction_fields",
        "audit_entries",
    ];

    println!("{:<20} {:>8}", "tabel", "baris");
    println!("{}", "-".repeat(29));
    for t in tables {
        let (n,): (i64,) = sqlx::query_as(&format!("SELECT COUNT(*) FROM {t}"))
            .fetch_one(pool)
            .await?;
        println!("{t:<20} {n:>8}");
    }
    Ok(())
}

/// Ringkasan PO per status + nilai total (untuk dashboard sederhana).
pub async fn print_status(pool: &SqlitePool) -> Result<()> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT status, COUNT(*), COALESCE(SUM(total_amount), 0)
           FROM purchase_orders GROUP BY status ORDER BY status",
    )
    .fetch_all(pool)
    .await?;

    if rows.is_empty() {
        println!("belum ada PO di database. Jalankan: po-app seed-synthetic");
        return Ok(());
    }

    println!("{:<16} {:>6} {:>18}", "status", "jumlah", "nilai total");
    println!("{}", "-".repeat(42));
    let mut total_count = 0i64;
    let mut total_value = 0i64;
    for (status, count, value) in &rows {
        println!(
            "{status:<16} {count:>6} {:>18}",
            po_core::money::format_thousands(*value)
        );
        total_count += count;
        total_value += value;
    }
    println!("{}", "-".repeat(42));
    println!(
        "{:<16} {:>6} {:>18}",
        "TOTAL",
        total_count,
        po_core::money::format_thousands(total_value)
    );
    Ok(())
}
