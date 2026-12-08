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
}
