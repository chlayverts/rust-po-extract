//! # po-app
//!
//! Titik masuk aplikasi. Pada tahap ini aplikasi masih berupa **perkakas CLI** yang
//! menyiapkan lingkungan (database, seed, pemeriksaan), karena lapisan web (Axum +
//! Leptos) baru dibangun pada Fase C (lihat `docs/05` §3).
//!
//! Perintah:
//! ```text
//! po-app migrate          # jalankan migrasi
//! po-app seed             # muat data contoh (db/seed.sql)
//! po-app seed-synthetic   # muat dataset sintetis (data/synthetic/seed.sql)
//! po-app check            # verifikasi skema + hitung isi tabel
//! po-app status           # tampilkan ringkasan PO per status
//! ```

mod cli;
mod config;

use anyhow::{Context, Result};
use clap::Parser;
use cli::{Cli, Command};

#[tokio::main]
async fn main() -> Result<()> {
    // `Cli::parse` boleh gagal hanya untuk argumen yang salah; itu bukan error runtime.
    let cli = Cli::parse();

    config::init_tracing(&cli.log_level);

    let cfg = config::Config::from_env()?;
    tracing::debug!(database_url = %cfg.database_url, "konfigurasi dimuat");

    match cli.command {
        Command::Migrate => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            println!("✔ migrasi selesai: {}", cfg.database_url);
        }

        Command::Seed => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            let sql = std::fs::read_to_string(&cfg.seed_file)
                .with_context(|| format!("tidak bisa membaca {}", cfg.seed_file))?;
            po_db::migrate::run_schema(&pool, &sql).await?;
            println!("✔ data contoh dimuat dari {}", cfg.seed_file);
        }

        Command::SeedSynthetic => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            let sql =
                std::fs::read_to_string(&cfg.synthetic_seed_file).with_context(|| {
                    format!(
                        "tidak bisa membaca {}. Jalankan dulu: python3 tools/dataset/build.py",
                        cfg.synthetic_seed_file
                    )
                })?;
            po_db::migrate::run_schema(&pool, &sql).await?;
            println!("✔ dataset sintetis dimuat dari {}", cfg.synthetic_seed_file);
        }

        Command::Check => {
            let pool = po_db::connect(&cfg.database_url).await?;
            let missing = po_db::migrate::verify_schema(&pool).await?;
            if missing.is_empty() {
                println!("✔ semua tabel ada ({} tabel)", po_db::migrate::EXPECTED_TABLES.len());
            } else {
                println!("✘ tabel hilang: {missing:?}");
                std::process::exit(2);
            }
            cli::print_counts(&pool).await?;
        }

        Command::Status => {
            let pool = po_db::connect(&cfg.database_url).await?;
            cli::print_status(&pool).await?;
        }

        Command::Serve => {
            // Lapisan web sengaja belum dibuat pada tahap ini agar inti penelitian
            // (OCR → LLM → validasi → skor) terbukti lebih dulu lewat CLI/tes.
            // Rencana lengkap: docs/02 §5 dan docs/05 Fase C.
            eprintln!(
                "Server web belum tersedia pada tahap ini (Fase C).\n\
                 Yang sudah ada:\n\
                 \x20 po-app migrate | seed | seed-synthetic | check | status\n\
                 \x20 cargo test -p po-core   (aturan bisnis)\n\
                 \x20 python3 tools/db/init_sqlite.py (verifikasi database)"
            );
            std::process::exit(3);
        }
    }

    Ok(())
}
