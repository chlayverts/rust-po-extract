//! Konfigurasi dari environment variable.
//!
//! Semua nilai punya default yang aman untuk demo lokal, sehingga `cargo run` langsung
//! berjalan tanpa `.env`. API key **tidak** diberi default, dan tidak pernah dicetak ke log.

use anyhow::{Context, Result};

pub struct Config {
    pub database_url: String,
    pub upload_dir: String,
    pub bind_addr: String,
    pub seed_file: String,
    pub synthetic_seed_file: String,
    pub llm_provider: String,
    pub llm_model: String,
    /// `mock` atau `tesseract`. Dibaca `OCR_ENGINE` (lihat docs/07 §2).
    pub ocr_engine: String,
    /// Folder `traineddata` Tesseract.
    pub tessdata: Option<String>,
    /// `REDIS_URL` — pembatas login bersama antar-replika (`redis://host:port`).
    ///
    /// Kosong berarti pembatas login disimpan di memori proses: benar untuk satu proses,
    /// tetapi batas percobaan menjadi dua kali lipat bila dijalankan dua replika, dan
    /// hilang setiap restart. Nilainya **tidak** dicetak ke log karena dapat memuat sandi.
    pub redis_url: Option<String>,
    /// `TRUST_PROXY=1` bila aplikasi berada di belakang reverse proxy milik sendiri.
    ///
    /// Hanya dengan ini `X-Forwarded-For` dibaca untuk pembatas login. Default **mati**:
    /// bila port 3000 terbuka langsung, header itu dapat dikarang klien dan akan membuat
    /// pembatas login tidak berguna.
    pub trust_proxy: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Ok(Config {
            database_url: env_or("DATABASE_URL", po_db::DEFAULT_URL),
            upload_dir: env_or("UPLOAD_DIR", "./data/uploads"),
            bind_addr: env_or("BIND_ADDR", "0.0.0.0:3000"),
            seed_file: env_or("SEED_FILE", "db/seed.sql"),
            synthetic_seed_file: env_or("SYNTHETIC_SEED_FILE", "data/synthetic/seed.sql"),
            llm_provider: env_or("LLM_PROVIDER", "mock"),
            llm_model: env_or("LLM_MODEL", "gpt-4o-mini"),
            ocr_engine: env_or("OCR_ENGINE", "mock"),
            tessdata: std::env::var("TESSDATA_PREFIX")
                .ok()
                .filter(|v| !v.is_empty()),
            // Nama variabel ditulis literal di sini (bukan lewat parameter fungsi) agar
            // `tools/ci/cek_docker.py` — yang mencari pemanggilan env var literal — tetap dapat
            // membuktikan bahwa setiap kunci di `.env.example` benar-benar dibaca kode.
            redis_url: std::env::var("REDIS_URL")
                .ok()
                .filter(|v| !v.trim().is_empty()),
            trust_proxy: env_bool(std::env::var("TRUST_PROXY").ok()),
        })
    }
}

/// Bacaan boolean dari nilai environment: `1`, `true`, `ya`, `on` (tanpa peduli huruf besar).
///
/// Nilai tak dikenal dianggap **mati** — untuk opsi keamanan, salah-baca yang aman adalah
/// "jangan percaya", bukan "percaya".
fn env_bool(nilai: Option<String>) -> bool {
    matches!(
        nilai
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "ya" | "yes" | "on"
    )
}

/// Peringatan bila konfigurasi berpotensi mengirim cookie sesi lewat HTTP polos.
///
/// `secure_flag()` hanya menambah `; Secure` bila `COOKIE_SECURE` disetel — default yang
/// benar untuk `localhost`, tetapi berbahaya bila server mengikat alamat non-loopback
/// (mis. `0.0.0.0` di VPS) tanpa HTTPS. Sebelumnya hal itu terjadi **tanpa sepatah kata
/// pun di log**, sehingga salah setel hanya terlihat bila seseorang memeriksa header.
pub fn peringatan_cookie_secure(bind_addr: &str, secure: bool) -> Option<String> {
    if secure || alamat_lokal(bind_addr) {
        return None;
    }
    Some(format!(
        "COOKIE_SECURE tidak disetel tetapi server mengikat {bind_addr} (bukan loopback): \
         cookie sesi akan terkirim lewat HTTP polos. Setel COOKIE_SECURE=1 bila diakses \
         lewat HTTPS (docs/14), atau BIND_ADDR=127.0.0.1:3000 bila hanya dipakai lokal."
    ))
}

/// Apakah alamat bind hanya dapat dijangkau dari mesin itu sendiri.
fn alamat_lokal(bind_addr: &str) -> bool {
    let tuan_rumah = match bind_addr.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => h,
        _ => bind_addr,
    };
    let tuan_rumah = tuan_rumah.trim_matches(|c| c == '[' || c == ']');
    matches!(tuan_rumah, "127.0.0.1" | "localhost" | "::1") || bind_addr == "::1"
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Inisialisasi logging. Level default: `info`, dapat diubah lewat `--log-level`.
pub fn init_tracing(level: &str) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(format!("info,po_app={level},po_db={level}"))
    });

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

/// Pastikan folder unggahan ada. Dipanggil oleh lapisan web pada Fase C.
#[allow(dead_code)]
pub fn ensure_upload_dir(path: &str) -> Result<()> {
    std::fs::create_dir_all(path).with_context(|| format!("gagal membuat folder {path}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_proxy_hanya_aktif_untuk_nilai_yang_jelas() {
        // Opsi keamanan: nilai tak dikenal berarti "jangan percaya".
        for nyala in ["1", "true", "TRUE", " ya ", "on", "yes"] {
            assert!(
                env_bool(Some(nyala.to_string())),
                "{nyala:?} harus dianggap aktif"
            );
        }
        for mati in ["", "0", "false", "tidak", "off", "2", "y"] {
            assert!(
                !env_bool(Some(mati.to_string())),
                "{mati:?} harus dianggap mati"
            );
        }
        assert!(!env_bool(None), "tidak disetel berarti mati");
    }

    #[test]
    fn peringatan_cookie_hanya_untuk_bind_non_lokal_tanpa_secure() {
        // Aman: sudah Secure, atau hanya bisa dijangkau dari mesin sendiri.
        for bind in ["127.0.0.1:3000", "localhost:3000", "[::1]:3000", "::1"] {
            assert!(
                peringatan_cookie_secure(bind, false).is_none(),
                "{bind} lokal: tidak perlu peringatan"
            );
        }
        assert!(peringatan_cookie_secure("0.0.0.0:3000", true).is_none());

        // Bahaya: terbuka ke jaringan, cookie tanpa `Secure`.
        for bind in ["0.0.0.0:3000", "192.168.1.10:3000", "po.example.ac.id:3000"] {
            let pesan = peringatan_cookie_secure(bind, false)
                .unwrap_or_else(|| panic!("{bind} harus memunculkan peringatan"));
            assert!(pesan.contains("COOKIE_SECURE"), "{pesan}");
            assert!(
                pesan.contains(bind),
                "pesan harus menyebut alamatnya: {pesan}"
            );
        }
    }
}
