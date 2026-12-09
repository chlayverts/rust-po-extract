//! Uji lapisan CLI: perintah yang benar-benar diketik operator.
//!
//! Kenapa terpisah dari `e2e_web.rs`: `po-app/src/main.rs` dan `cli.rs` sebelumnya **0 %
//! cakupan** — semua uji menyentuh fungsi pustaka, bukan permukaan yang dipakai operator.
//! Akibatnya salah pemetaan argumen, atau `PO_PASSWORD` yang tidak terbaca, tidak akan
//! memerahkan satu job pun. Insiden nyata (akun dibuat di volume database yang salah)
//! berakar pada celah yang sama: lapisan ini tidak pernah dieksekusi uji.
//!
//! Uji ini menjalankan **biner sungguhan** lewat `CARGO_BIN_EXE_po-app`, dengan database
//! SQLite sementara — tanpa jaringan, tanpa Docker.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dir_uji(nama: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NOMOR: AtomicUsize = AtomicUsize::new(0);
    let unik = NOMOR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("po-cli-{}-{nama}-{unik}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder sementara untuk uji CLI");
    dir
}

/// Jalankan biner dengan `DATABASE_URL` menunjuk folder uji.
///
/// `PO_PASSWORD` selalu dihapus lebih dulu kecuali diminta, supaya hasil uji tidak
/// bergantung pada environment mesin yang menjalankannya.
fn jalankan(dir: &Path, args: &[&str], sandi: Option<&str>) -> Output {
    let db = format!("sqlite://{}", dir.join("app.db").display());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_po-app"));
    cmd.args(args)
        .env("DATABASE_URL", db)
        .env("UPLOAD_DIR", dir.join("uploads"))
        .env_remove("PO_PASSWORD");
    if let Some(s) = sandi {
        cmd.env("PO_PASSWORD", s);
    }
    cmd.output().expect("biner po-app harus dapat dijalankan")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn buat_admin(dir: &Path) {
    let out = jalankan(
        dir,
        &[
            "create-user",
            "--email",
            "admin@pengadaan.local",
            "--name",
            "Administrator",
            "--role",
            "admin",
        ],
        Some("SandiKuat2026!"),
    );
    assert!(out.status.success(), "create-user gagal: {}", stderr(&out));
}

/// Database kosong: `users` harus memberi jalan keluar, bukan tabel kosong tanpa petunjuk.
#[test]
fn users_pada_database_kosong_memberi_jalan_keluar() {
    let dir = dir_uji("kosong");
    let out = jalankan(&dir, &["users"], None);
    assert!(out.status.success(), "users gagal: {}", stderr(&out));
    let teks = stdout(&out);
    assert!(teks.contains("belum ada pengguna"), "{teks}");
    assert!(
        teks.contains("create-user"),
        "harus memberi perintah untuk membuat akun: {teks}"
    );
}

/// `users` menampilkan akun yang ada — **tanpa** hash kata sandi.
#[test]
fn users_menampilkan_akun_tanpa_hash_sandi() {
    let dir = dir_uji("daftar");
    buat_admin(&dir);

    let out = jalankan(&dir, &["users"], None);
    assert!(out.status.success(), "users gagal: {}", stderr(&out));
    let teks = stdout(&out);
    assert!(teks.contains("admin@pengadaan.local"), "{teks}");
    assert!(teks.contains("Administrator"), "{teks}");
    assert!(teks.contains("admin"), "peran harus tampil: {teks}");
    assert!(
        !teks.contains("$argon2"),
        "hash kata sandi tidak boleh tercetak: {teks}"
    );
}

/// `reset-password` mengganti sandi akun yang ada dan melaporkan pencabutan sesi.
#[test]
fn reset_password_mengganti_sandi_dan_melaporkan_sesi() {
    let dir = dir_uji("reset");
    buat_admin(&dir);

    let out = jalankan(
        &dir,
        &[
            "reset-password",
            "--email",
            "admin@pengadaan.local",
            "--password",
            "SandiBaru2026!",
        ],
        None,
    );
    assert!(out.status.success(), "reset gagal: {}", stderr(&out));
    let teks = stdout(&out);
    assert!(teks.contains("disetel ulang"), "{teks}");
    assert!(
        teks.contains("sesi lama dicabut"),
        "operator harus tahu sesi dicabut: {teks}"
    );

    // Perintah yang sama untuk email yang tidak ada harus gagal dengan pesan yang jelas,
    // bukan sukses palsu.
    let out = jalankan(
        &dir,
        &[
            "reset-password",
            "--email",
            "tidak-ada@pengadaan.local",
            "--password",
            "SandiBaru2026!",
        ],
        None,
    );
    assert!(!out.status.success(), "email tak dikenal harus gagal");
    assert!(
        stderr(&out).contains("tidak ditemukan"),
        "pesan harus menyebut penyebabnya: {}",
        stderr(&out)
    );
}

/// Tanpa `--password` dan tanpa `PO_PASSWORD`, perintah berhenti dengan petunjuk — bukan
/// diam-diam memakai sandi kosong.
#[test]
fn reset_password_tanpa_sandi_berhenti_dengan_petunjuk() {
    let dir = dir_uji("tanpa-sandi");
    buat_admin(&dir);

    let out = jalankan(
        &dir,
        &["reset-password", "--email", "admin@pengadaan.local"],
        None,
    );
    assert!(!out.status.success(), "tanpa sandi harus gagal");
    let pesan = stderr(&out);
    assert!(
        pesan.contains("PO_PASSWORD"),
        "petunjuk harus menyebut PO_PASSWORD: {pesan}"
    );
}
