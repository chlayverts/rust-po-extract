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

    /// Jadwalkan ulang job ekstraksi yang sudah gagal final.
    ///
    /// Worker memberi kesempatan otomatis dua kali (jeda 30 detik, lalu 2 menit) untuk
    /// kegagalan yang bersifat sesaat. Setelah itu job menjadi final dan hanya
    /// perintah ini yang dapat menghidupkannya lagi — satu kesempatan per permintaan,
    /// supaya berkas yang memang tidak bisa diproses tidak memutar antrean selamanya.
    RetryFailed,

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

    /// Daftar pengguna (id, email, nama, peran) — tanpa hash kata sandi.
    Users,

    /// Setel ulang kata sandi pengguna yang sudah ada, dan cabut seluruh sesinya.
    ///
    /// Berbeda dari `create-user` yang gagal bila email sudah terdaftar: perintah ini
    /// memang untuk akun yang **sudah ada** dan sandinya tidak diketahui lagi.
    ResetPassword {
        /// Email pengguna yang sandinya disetel ulang.
        #[arg(long)]
        email: String,

        /// Kata sandi baru. Bila kosong, dibaca dari environment `PO_PASSWORD`.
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
        // `t` berasal dari daftar tabel tetap di atas — bukan input pengguna.
        let (n,): (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {t}")))
            .fetch_one(pool)
            .await?;
        println!("{t:<20} {n:>8}");
    }
    Ok(())
}

/// Ringkasan PO per status + nilai total (untuk dashboard sederhana).
///
/// Dua tabel, bukan satu, karena status dan prioritas menjawab pertanyaan yang berbeda:
/// status menjawab "sejauh mana dokumen diproses", prioritas menjawab "mana yang harus
/// dikerjakan lebih dulu". Menggabungkannya menjadi satu tabel silang akan membuat
/// barisnya berlipat tanpa menambah informasi yang dipakai orang.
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

    print_priority_summary(pool).await
}

/// Ringkasan PO per prioritas, plus berapa yang **belum diproses** — angka terakhir itu
/// yang menentukan urutan kerja: PO mendesak yang masih `draft`/`extracted` adalah
/// pekerjaan yang tertinggal, sedangkan yang sudah `approved` tidak lagi mendesak.
async fn print_priority_summary(pool: &SqlitePool) -> Result<()> {
    // `source` dikelompokkan apa adanya (termasuk NULL) karena kolom itu yang membuat klaim
    // "terdeteksi dari dokumen" bisa diperiksa: baris tanpa asal tidak boleh ikut dihitung.
    // Urutan sengaja tidak memakai `NULLS LAST`: pada SQLite lama klausa itu galat sintaks,
    // dan urutan baris di sini tidak menentukan apa pun — yang dibaca orang adalah angkanya.
    let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT priority, priority_source, COUNT(*)
           FROM purchase_orders GROUP BY priority, priority_source
          ORDER BY priority DESC, priority_source",
    )
    .fetch_all(pool)
    .await?;

    println!();
    println!("prioritas (asal)");
    println!("{:<10} {:<12} {:>6}", "prioritas", "asal", "jumlah");
    println!("{}", "-".repeat(30));
    for (priority, source, count) in &rows {
        println!(
            "{priority:<10} {:<12} {count:>6}",
            source.as_deref().unwrap_or("(tidak dicatat)")
        );
    }

    // Satu angka yang bisa langsung dipakai: dokumen mendesak yang belum selesai.
    let (outstanding,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM purchase_orders
          WHERE priority = 'urgent'
            AND status IN ('draft','extracted','needs_review','auto_accepted')",
    )
    .fetch_one(pool)
    .await?;
    println!();
    println!("mendesak & belum selesai: {outstanding}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urai(args: &[&str]) -> Result<Cli, clap::Error> {
        let mut argv = vec!["po-app"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv)
    }

    /// `users` adalah perintah tanpa argumen: salah mendefinisikan bentuknya berarti operator
    /// melihat galat "unrecognized subcommand" untuk hal yang seharusnya sederhana.
    #[test]
    fn perintah_users_dikenali_tanpa_argumen() {
        let cli = urai(&["users"]).expect("users harus sah");
        assert!(matches!(cli.command, Command::Users));
    }

    #[test]
    fn reset_password_menerima_sandi_lewat_argumen_atau_environment() {
        let cli = urai(&["reset-password", "--email", "a@pengadaan.local"]).expect("sah");
        match cli.command {
            Command::ResetPassword { email, password } => {
                assert_eq!(email, "a@pengadaan.local");
                assert!(
                    password.is_none(),
                    "tanpa --password harus None supaya PO_PASSWORD yang dipakai"
                );
            }
            lain => panic!("perintah salah: {lain:?}"),
        }

        let cli = urai(&[
            "reset-password",
            "--email",
            "a@pengadaan.local",
            "--password",
            "sandi-baru-123",
        ])
        .expect("sah");
        match cli.command {
            Command::ResetPassword { password, .. } => {
                assert_eq!(password.as_deref(), Some("sandi-baru-123"));
            }
            lain => panic!("perintah salah: {lain:?}"),
        }
    }

    #[test]
    fn retry_failed_dikenali() {
        let cli = urai(&["retry-failed"]).expect("sah");
        assert!(matches!(cli.command, Command::RetryFailed));
    }

    /// Tanpa `--email`, clap harus menolak — bukan diam-diam memakai string kosong dan
    /// menghasilkan galat "pengguna tidak ditemukan" yang menyesatkan.
    #[test]
    fn reset_password_tanpa_email_ditolak_clap() {
        let galat = urai(&["reset-password"]).expect_err("--email wajib");
        let teks = galat.to_string();
        assert!(teks.contains("--email"), "{teks}");
    }
}
