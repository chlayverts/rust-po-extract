//! # po-llm
//!
//! Abstraksi penyedia LLM untuk mengubah teks OCR menjadi JSON terstruktur.
//!
//! ## Mengapa memakai trait
//!
//! 1. **Tidak terkunci pada satu vendor.** Skripsi ini mengevaluasi lebih dari satu model
//!    (eksperimen E3 di `docs/06`); mengganti model tidak boleh berarti menulis ulang pipeline.
//! 2. **Bisa diuji tanpa API key.** [`mock`] menghasilkan keluaran deterministik sehingga
//!    seluruh pipeline dan evaluasi bisa dijalankan luring (penting saat sidang).
//! 3. **Keamanan.** API key hanya hidup di proses server; trait ini tidak pernah dipanggil
//!    dari kode browser (Leptos hydrate).
//!
//! ## Dua bentuk masukan
//!
//! [`LlmProvider::extract`] menerima **teks** (jalur OCR→LLM). Untuk E4 (`docs/06` §2) ada
//! [`LlmProvider::extract_image`] yang mengirim gambar langsung ke model multimodal. Bawaan
//! implementasinya menolak dengan [`LlmError::Unsupported`], sehingga provider yang belum
//! mendukung tidak bisa "diam-diam" mengabaikan gambar dan menjawab dari teks kosong.
//!
//! ## Yang tidak dilakukan modul ini
//!
//! Mempercayai keluaran model. Hasil selalu berupa [`ExtractionOutput`] mentah, lalu
//! dinormalisasi dan divalidasi oleh `po-core`. LLM **tidak** diminta memberi skor
//! keyakinan — skor dihitung sistem (lihat `po_core::confidence`).
#![forbid(unsafe_code)]

pub mod http;
pub mod mock;
pub mod multimodal;
pub mod prompt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Keluaran satu pemanggilan LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionOutput {
    /// JSON apa adanya dari model (belum dipercaya, belum divalidasi).
    pub raw: String,
    /// Model yang benar-benar dipakai (untuk `extraction_jobs.llm_model`).
    pub model: String,
    pub provider: String,
    /// Jumlah token bila penyedia melaporkannya (dipakai untuk analisis biaya di BAB 5).
    pub tokens_used: Option<i64>,
    /// Waktu tunggu dalam milidetik.
    pub latency_ms: i64,
    /// `finish_reason` dari penyedia (mis. `length` menandakan jawaban terpotong).
    pub finish_reason: Option<String>,
}

impl ExtractionOutput {
    /// Apakah jawaban terpotong karena batas token? Ini penyebab umum JSON tidak valid,
    /// dan harus dibedakan dari "model memberi JSON salah" saat menganalisis error.
    pub fn truncated(&self) -> bool {
        matches!(
            self.finish_reason.as_deref(),
            Some("length") | Some("max_tokens") | Some("MAX_TOKENS")
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("API key untuk provider '{0}' belum diset")]
    MissingApiKey(String),

    #[error("provider '{0}' tidak dikenal (pilihan: mock | openai | gemini | groq)")]
    UnknownProvider(String),

    #[error("autentikasi gagal: periksa API key")]
    Auth,

    #[error("kuota/rate limit tercapai (HTTP {0}); coba lagi beberapa saat")]
    RateLimited(u16),

    /// Kuota **habis** (bukan sekadar lambat): `insufficient_quota`, tagihan belum dibayar,
    /// atau langganan berakhir. Mencoba ulang hanya menghabiskan waktu worker — berkas lain
    /// di antrean menunggu tanpa alasan.
    #[error(
        "kuota API habis: {0} — percobaan ulang tidak akan menolong, periksa tagihan/langganan"
    )]
    Quota(String),

    /// Model atau filter penyedia menolak menjawab (refusal OpenAI, `blockReason` Gemini).
    /// Ini bukan galat jaringan dan bukan bug kita; operator perlu tahu **apa** yang menolak
    /// supaya bisa memutuskan: lewati berkas, atau buang kolom yang memicu penolakan.
    #[error("penyedia menolak menjawab: {0}")]
    Refused(String),

    #[error("permintaan ditolak penyedia (HTTP {status}): {message}")]
    BadRequest { status: u16, message: String },

    #[error("kesalahan jaringan: {0}")]
    Network(String),

    #[error("jawaban model bukan JSON: {0}")]
    InvalidJson(String),

    #[error("jawaban model kosong")]
    Empty,

    #[error("provider '{0}' tidak mendukung masukan gambar (multimodal)")]
    Unsupported(String),

    #[error("konfigurasi tidak valid: {0}")]
    Config(String),
}

impl LlmError {
    /// Apakah galat ini **layak dicoba ulang**?
    ///
    /// Antrean punya kebijakan coba-ulang sendiri (jeda 1, 2, … menit). Tanpa pembeda ini,
    /// API key salah atau kuota habis ikut dicoba ulang sampai batas percobaan: worker sibuk,
    /// berkas lain menunggu, dan hasilnya pasti sama. Hanya gangguan **sesaat** yang kembali
    /// `true`.
    ///
    /// Pembedanya bukan "galat atau bukan", tetapi "apakah masukan yang sama bisa memberi
    /// hasil berbeda":
    ///
    /// - `RateLimited`, `Network` — gangguan sesaat, ya;
    /// - `MissingApiKey`, `Auth`, `Quota`, `Config` — salah konfigurasi, tidak akan berubah
    ///   sampai operator bertindak;
    /// - `Refused`, `BadRequest`, `Unsupported` — penyedia menolak masukan ini;
    /// - `InvalidJson`, `Empty` — suhu 0, prompt sama, keluaran sama (yang perlu diperbaiki
    ///   promptnya, bukan menjalankannya lagi).
    pub fn boleh_ulang(&self) -> bool {
        matches!(self, LlmError::RateLimited(_) | LlmError::Network(_))
    }
}

/// Antarmuka penyedia LLM.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Nama provider untuk log & audit (`openai`, `gemini`, `groq`, `mock`).
    fn name(&self) -> &str;

    /// Nama model yang dipakai.
    fn model(&self) -> &str;

    /// Ubah teks OCR menjadi JSON PO.
    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError>;

    /// Ekstrak langsung dari **gambar** dokumen (jalur multimodal, E4).
    ///
    /// Bawaan: menolak. Provider yang mendukung menimpanya. Sengaja tidak ada fallback ke
    /// `extract("")`, karena hasil kosong akan tampak seperti "multimodal gagal mengekstrak"
    /// padahal sebenarnya tidak pernah dicoba.
    async fn extract_image(&self, image: &[u8], mime: &str) -> Result<ExtractionOutput, LlmError> {
        let _ = (image, mime);
        Err(LlmError::Unsupported(self.name().to_string()))
    }
}

/// Parameter pemanggilan yang memengaruhi kualitas & biaya.
#[derive(Debug, Clone)]
pub struct LlmOptions {
    /// Suhu **wajib 0** untuk ekstraksi: keluaran harus dapat direproduksi.
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    /// Berapa kali mencoba ulang pada rate limit / gangguan jaringan.
    pub max_retries: u32,
}

impl Default for LlmOptions {
    fn default() -> Self {
        LlmOptions {
            temperature: 0.0,
            max_tokens: 1500,
            timeout_secs: 60,
            max_retries: 2,
        }
    }
}

/// Pilih provider dari konfigurasi.
///
/// Kunci API dibaca dari environment dengan nama baku; nilai tidak pernah dicetak ke log.
/// Provider dari konfigurasi **dengan template prompt eksplisit** (E2: prompt v1 vs v2).
///
/// Versi tanpa `prompt` memakai prompt bawaan di dalam provider; versi ini menyuntikkan
/// template dari folder `prompts/` sehingga perbedaan hasil benar-benar disebabkan oleh
/// prompt, bukan oleh perbedaan kode. Provider `mock` mengabaikan template (keluarannya
/// heuristik) — itu dicatat sebagai peringatan di laporan eksperimen.
pub fn provider_from_config_with_prompt(
    choice: &str,
    model: Option<&str>,
    options: LlmOptions,
    prompt: Option<crate::prompt::PromptPair>,
) -> Result<Box<dyn LlmProvider>, LlmError> {
    match choice {
        "mock" => Ok(Box::new(mock::MockProvider::deterministic())),
        "openai" => {
            let key = std::env::var("OPENAI_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("openai".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("openai".into()));
            }
            let p = http::OpenAiProvider::new(key, model.unwrap_or("gpt-4o-mini"), options);
            Ok(Box::new(match prompt {
                Some(prompt) => p.with_prompt(prompt),
                None => p,
            }))
        }
        "groq" => {
            let key = std::env::var("GROQ_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("groq".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("groq".into()));
            }
            let p = http::OpenAiProvider::compatible(
                "groq",
                "https://api.groq.com/openai/v1/chat/completions",
                key,
                model.unwrap_or("llama-3.3-70b-versatile"),
                options,
            );
            Ok(Box::new(match prompt {
                Some(prompt) => p.with_prompt(prompt),
                None => p,
            }))
        }
        "gemini" => {
            let key = std::env::var("GEMINI_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("gemini".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("gemini".into()));
            }
            let p = http::GeminiProvider::new(key, model.unwrap_or("gemini-2.0-flash"), options);
            Ok(Box::new(match prompt {
                Some(prompt) => p.with_prompt(prompt),
                None => p,
            }))
        }
        other => Err(LlmError::UnknownProvider(other.to_string())),
    }
}

pub fn provider_from_config(
    choice: &str,
    model: Option<&str>,
    options: LlmOptions,
) -> Result<Box<dyn LlmProvider>, LlmError> {
    match choice {
        "mock" => Ok(Box::new(mock::MockProvider::deterministic())),
        "openai" => {
            let key = std::env::var("OPENAI_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("openai".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("openai".into()));
            }
            Ok(Box::new(http::OpenAiProvider::new(
                key,
                model.unwrap_or("gpt-4o-mini"),
                options,
            )))
        }
        "groq" => {
            // Groq memakai API yang kompatibel dengan OpenAI, hanya base URL berbeda.
            let key = std::env::var("GROQ_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("groq".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("groq".into()));
            }
            Ok(Box::new(http::OpenAiProvider::compatible(
                "groq",
                "https://api.groq.com/openai/v1/chat/completions",
                key,
                model.unwrap_or("llama-3.3-70b-versatile"),
                options,
            )))
        }
        "gemini" => {
            let key = std::env::var("GEMINI_API_KEY")
                .map_err(|_| LlmError::MissingApiKey("gemini".into()))?;
            if key.trim().is_empty() {
                return Err(LlmError::MissingApiKey("gemini".into()));
            }
            Ok(Box::new(http::GeminiProvider::new(
                key,
                model.unwrap_or("gemini-2.0-flash"),
                options,
            )))
        }
        other => Err(LlmError::UnknownProvider(other.to_string())),
    }
}

/// Ambil JSON dari teks jawaban yang mungkin dibungkus markdown fence atau penjelasan.
///
/// Dipakai oleh semua provider sebagai lapisan pertama sebelum `po_core::schema::parse_llm_json`
/// memvalidasi strukturnya. Dua fungsi berbeda peran: yang ini "mengambil bagian JSON",
/// yang di `po-core` "memetakan ke tipe dengan toleransi field hilang".
pub fn strip_code_fence(raw: &str) -> &str {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        return rest.trim_end().trim_end_matches("```").trim();
    }
    if let Some(rest) = t.strip_prefix("```") {
        return rest.trim_end().trim_end_matches("```").trim();
    }
    if let (Some(start), Some(end)) = (t.find('{'), t.rfind('}')) {
        if start < end {
            return &t[start..=end];
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_fence_markdown() {
        assert_eq!(strip_code_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_code_fence("```\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_code_fence("{\"a\":1}"), "{\"a\":1}");
    }

    #[test]
    fn strip_fence_dengan_teks_pembuka() {
        assert_eq!(
            strip_code_fence("Berikut hasilnya:\n{\"a\":1}\nTerima kasih."),
            "{\"a\":1}"
        );
    }

    #[test]
    fn strip_fence_tidak_merusak_teks_biasa() {
        assert_eq!(strip_code_fence("bukan json"), "bukan json");
        assert_eq!(strip_code_fence(""), "");
    }

    #[test]
    fn deteksi_jawaban_terpotong() {
        let mut out = ExtractionOutput {
            raw: "{\"po_number\": \"PO/202".into(),
            model: "m".into(),
            provider: "p".into(),
            tokens_used: Some(1500),
            latency_ms: 900,
            finish_reason: Some("length".into()),
        };
        assert!(out.truncated());
        out.finish_reason = Some("stop".into());
        assert!(!out.truncated());
        out.finish_reason = None;
        assert!(!out.truncated());
    }

    #[test]
    fn provider_mock_selalu_bisa_dibuat() {
        let p = provider_from_config("mock", None, LlmOptions::default()).unwrap();
        assert_eq!(p.name(), "mock");
    }

    /// Kebijakan coba-ulang antrean bersandar pada pemetaan ini. Diuji berurutan supaya
    /// varian baru wajib memilih sisi — bukan diam-diam dianggap layak diulang.
    #[test]
    fn hanya_gangguan_sesaat_yang_boleh_diulang() {
        let sesaat = [
            LlmError::RateLimited(429),
            LlmError::Network("koneksi putus".into()),
        ];
        for e in &sesaat {
            assert!(e.boleh_ulang(), "{e} seharusnya boleh diulang");
        }

        let permanen = [
            LlmError::MissingApiKey("openai".into()),
            LlmError::UnknownProvider("wat".into()),
            LlmError::Auth,
            LlmError::Quota("insufficient_quota".into()),
            LlmError::Refused("diblokir filter penyedia (SAFETY)".into()),
            LlmError::BadRequest {
                status: 400,
                message: "API key tidak valid".into(),
            },
            LlmError::InvalidJson("bukan JSON".into()),
            LlmError::Empty,
            LlmError::Unsupported("mock".into()),
            LlmError::Config("model kosong".into()),
        ];
        for e in &permanen {
            assert!(
                !e.boleh_ulang(),
                "{e} tidak akan berubah bila diulang; jangan jadwalkan ulang"
            );
        }
    }

    #[test]
    fn provider_tidak_dikenal() {
        match provider_from_config("wat", None, LlmOptions::default()) {
            Err(LlmError::UnknownProvider(s)) => assert_eq!(s, "wat"),
            other => panic!(
                "harus UnknownProvider, dapat {:?}",
                other.map(|p| p.name().to_string())
            ),
        }
    }

    #[test]
    fn provider_cloud_tanpa_key_memberi_pesan_jelas() {
        // Kunci dihapus hanya untuk pengujian; ini aman karena test berjalan sendiri.
        std::env::remove_var("OPENAI_API_KEY");
        match provider_from_config("openai", None, LlmOptions::default()) {
            Err(LlmError::MissingApiKey(p)) => assert_eq!(p, "openai"),
            Err(e) => panic!("error tak terduga: {e}"),
            Ok(_) => panic!("harusnya gagal tanpa API key"),
        }
    }

    #[test]
    fn opsi_bawaan_aman_untuk_ekstraksi() {
        let o = LlmOptions::default();
        assert_eq!(o.temperature, 0.0, "suhu wajib 0");
        assert!(o.max_tokens >= 1000);
        assert!(o.timeout_secs >= 30);
    }
}
