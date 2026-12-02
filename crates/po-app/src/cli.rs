//! Definisi perintah CLI dan perintah pelaporan.

use anyhow::Result;
use clap::{Parser, Subcommand};
use sqlx::SqlitePool;

#[derive(Parser, Debug)]
#[command(
    name = "po-app",
    version,
    about = "Sistem administrasi pengadaan dengan ekstraksi Purchase Order (LLM + OCR)",
    long_about = "Perkakas penyiapan, ekstraksi, dan pemeriksaan sistem.\n\
                  Lapisan web (Axum + SSR) tersedia lewat `serve` — lihat docs/09."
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

    /// Ekstrak satu atau beberapa berkas PO (OCR → LLM → validasi → simpan).
    Extract {
        /// Berkas yang diproses. Bisa lebih dari satu.
        #[arg(required = true)]
        files: Vec<std::path::PathBuf>,

        /// Jangan simpan ke database (hanya tampilkan hasil).
        #[arg(long)]
        dry_run: bool,

        /// Cetak hasil JSON ternormalisasi ke stdout.
        #[arg(long)]
        json: bool,

        /// Tulis teks OCR ke `<berkas>.ocr.txt` — berguna untuk menyiapkan dataset
        /// `source.txt` dan untuk analisis error OCR (E-OCR) di BAB 5.
        #[arg(long)]
        dump_text: bool,

        /// Versi prompt yang dipakai (`v1`|`v2`).
        #[arg(long, default_value = "v2")]
        prompt: String,
    },

    /// Ekstrak semua berkas unggahan yang belum pernah diproses (antrean web).
    ///
    /// Alur yang disarankan: unggah lewat `/upload`, lalu jalankan perintah ini.
    /// Ekstraksi sengaja **tidak** dijalankan di dalam request HTTP karena prosesnya
    /// panjang (OCR + LLM) dan akan menahan koneksi peramban.
    ExtractQueue {
        /// Jumlah berkas maksimum yang diproses sekali jalan.
        #[arg(long, default_value_t = 10)]
        limit: i64,

        /// Jangan simpan ke database (hanya tampilkan hasil).
        #[arg(long)]
        dry_run: bool,

        /// Versi prompt yang dipakai (`v1`|`v2`).
        #[arg(long, default_value = "v2")]
        prompt: String,
    },

    /// Periksa kesiapan lingkungan (Tesseract, Poppler, API key, database).
    Doctor,

    /// Jalankan server web (Axum + SSR, JSON API untuk Leptos).
    Serve {
        /// Alamat bind. Default dari `BIND_ADDR` (0.0.0.0:3000).
        #[arg(long)]
        bind: Option<String>,
    },

    /// Buat akun pengguna baru (kata sandi di-hash argon2id).
    CreateUser {
        /// Email pengguna.
        #[arg(long)]
        email: String,

        /// Nama yang ditampilkan.
        #[arg(long)]
        name: String,

        /// Peran: admin | staf | pimpinan.
        #[arg(long, default_value = "staf")]
        role: String,

        /// Kata sandi. Bila kosong, dibaca dari environment `PO_PASSWORD`
        /// (menghindari kata sandi tersimpan di riwayat shell).
        #[arg(long)]
        password: Option<String>,
    },

    /// Cetak hash argon2id untuk sebuah kata sandi (tanpa menyimpan apa pun).
    ///
    /// Berguna bila hash perlu ditempel manual ke `db/seed.sql` atau untuk
    /// memverifikasi bahwa hash lama masih dapat diverifikasi.
    HashPassword {
        /// Kata sandi. Bila kosong, dibaca dari `PO_PASSWORD`.
        #[arg(long)]
        password: Option<String>,
    },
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
