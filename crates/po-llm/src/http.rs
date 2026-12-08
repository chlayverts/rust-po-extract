//! Provider HTTP: OpenAI (dan API kompatibel seperti Groq) serta Google Gemini.
//!
//! ## Keputusan yang relevan untuk BAB 4
//!
//! - **`temperature = 0`** — ekstraksi harus dapat direproduksi; tanpa ini, percobaan
//!   ulang pada dokumen yang sama bisa memberi angka berbeda dan tabel BAB 5 goyah.
//! - **`response_format: json_object`** (OpenAI) / `responseMimeType` (Gemini) — memaksa
//!   keluaran JSON dan menghilangkan sebagian besar kasus "model menulis penjelasan".
//! - **Timeout + retry terbatas** — dengan `max_retries` kecil, karena pipeline sudah punya
//!   jalur "needs_review"; menunggu terlalu lama lebih merugikan operator.
//! - **Rate limit (429) dibedakan dari auth (401)** — pesan berbeda, penanganan berbeda:
//!   429 → coba ulang; 401 → berhenti dan beri tahu operator.
//! - **Tidak ada logging isi prompt** pada level `info`: teks PO bisa memuat data komersial.

use async_trait::async_trait;
use serde_json::{json, Value};
use std::time::Duration;

use crate::{prompt::PromptPair, ExtractionOutput, LlmError, LlmOptions, LlmProvider};

/// Prompt bawaan bila pemanggil tidak menyediakan template.
///
/// Disediakan agar modul ini bisa dipakai mandiri (mis. di unit test) tanpa membaca
/// berkas. Pipeline sungguhan selalu memakai template dari folder `prompts/`.
const FALLBACK_SYSTEM: &str = "Anda adalah mesin ekstraksi data Purchase Order. \
Keluarkan HANYA JSON sesuai skema. Gunakan null bila nilai tidak ada. \
Nominal dalam rupiah integer, tanggal format YYYY-MM-DD. Jangan menghitung ulang total.";

pub struct OpenAiProvider {
    provider_name: String,
    base_url: String,
    api_key: String,
    model: String,
    options: LlmOptions,
    prompt: Option<PromptPair>,
    client: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(api_key: String, model: &str, options: LlmOptions) -> Self {
        Self::compatible(
            "openai",
            "https://api.openai.com/v1/chat/completions",
            api_key,
            model,
            options,
        )
    }

    /// Provider apa pun yang memakai format request/response OpenAI.
    pub fn compatible(
        provider_name: &str,
        base_url: &str,
        api_key: String,
        model: &str,
        options: LlmOptions,
    ) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(options.timeout_secs))
            .build()
            .unwrap_or_else(|e| {
                // Klien tanpa konfigurasi tetap lebih baik daripada panic; timeout
                // akan ditangani oleh `tokio::time::timeout` di lapisan pemanggil.
                tracing::warn!(error = %e, "gagal membuat HTTP client dengan timeout");
                reqwest::Client::new()
            });

        OpenAiProvider {
            provider_name: provider_name.to_string(),
            base_url: base_url.to_string(),
            api_key,
            model: model.to_string(),
            options,
            prompt: None,
            client,
        }
    }

    pub fn with_prompt(mut self, prompt: PromptPair) -> Self {
        self.prompt = Some(prompt);
        self
    }

    fn system_prompt(&self) -> &str {
        self.prompt
            .as_ref()
            .map(|p| p.system.as_str())
            .unwrap_or(FALLBACK_SYSTEM)
    }

    fn user_prompt(&self, ocr_text: &str) -> String {
        match &self.prompt {
            Some(p) => p.render(ocr_text),
            None => {
                format!("TEKS OCR DOKUMEN PURCHASE ORDER:\n---\n{ocr_text}\n---\nKeluarkan JSON.")
            }
        }
    }

    fn build_body(&self, ocr_text: &str) -> Value {
        json!({
            "model": self.model,
            "temperature": self.options.temperature,
            "max_tokens": self.options.max_tokens,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": self.system_prompt() },
                { "role": "user", "content": self.user_prompt(ocr_text) }
            ]
        })
    }

    /// Body untuk masukan gambar (E4).
    ///
    /// `response_format: json_object` dipertahankan agar keluaran tetap JSON — perbedaan
    /// hasil E4 harus berasal dari **jenis masukan**, bukan dari bentuk jawaban yang berbeda.
    /// `detail: "high"` dipakai karena PO berisi angka dengan huruf kecil; mode `low`
    /// (512×512) akan menghapus digit yang justru menjadi inti pengukuran.
    fn build_vision_body(&self, data_uri: &str) -> Value {
        json!({
            "model": self.model,
            "temperature": self.options.temperature,
            "max_tokens": self.options.max_tokens,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": self.system_prompt() },
                {
                    "role": "user",
                    "content": [
                        { "type": "text", "text": self.user_prompt("") },
                        { "type": "image_url", "image_url": { "url": data_uri, "detail": "high" } }
                    ]
                }
            ]
        })
    }
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.provider_name
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError> {
        let body = self.build_body(ocr_text);
        self.send(body).await
    }

    async fn extract_image(&self, image: &[u8], mime: &str) -> Result<ExtractionOutput, LlmError> {
        // MIME ditentukan dari **isi** berkas, bukan dari argumen/ekstensi: salah MIME
        // membuat penyedia menolak permintaan dengan pesan yang membingungkan.
        let sniffed =
            crate::multimodal::validate_image(image).map_err(|e| LlmError::BadRequest {
                status: 0,
                message: e,
            })?;
        if !mime.is_empty() && mime != sniffed {
            tracing::warn!(
                mime,
                sniffed,
                "MIME dari pemanggil berbeda; memakai hasil deteksi isi"
            );
        }
        let uri = crate::multimodal::data_uri(sniffed, image);
        self.send(self.build_vision_body(&uri)).await
    }
}

/// Kirim permintaan dengan timeout keras dan percobaan ulang untuk 429/5xx.
///
/// **Satu** implementasi untuk OpenAI **dan** Gemini. Sebelumnya hanya jalur OpenAI
/// yang mencoba ulang; Gemini (`--provider gemini` di E2/E3/E4) langsung gagal pada
/// 429 pertama — perbandingan prompt/model jadi mengukur ketahanan jaringan, bukan
/// kualitas prompt. Perbedaan kebijakan retry antar-penyedia juga akan membuat E4
/// mencampur pengaruh jenis masukan dengan pengaruh retry.
///
/// `build` dipanggil ulang setiap percobaan (`RequestBuilder` tidak bisa dikloning
/// setelah body di-*stream*). Mengembalikan status akhir + body teks; pemanggil yang
/// memetakan status menjadi galat.
async fn send_with_retry<F>(
    client: &reqwest::Client,
    options: &LlmOptions,
    build: F,
) -> Result<(u16, String), LlmError>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let mut attempt = 0u32;
    loop {
        // Timeout keras di sini, bukan hanya di klien: klien bisa saja jatuh ke
        // `Client::default()` (tanpa timeout) saat builder gagal dikonfigurasi.
        let timeout = Duration::from_secs(options.timeout_secs.max(1));
        let response = tokio::time::timeout(timeout, build().send())
            .await
            .map_err(|_| {
                LlmError::Network(format!(
                    "permintaan melewati batas waktu {} detik",
                    options.timeout_secs
                ))
            })?
            .map_err(|e| LlmError::Network(e.to_string()))?;

        let status = response.status().as_u16();
        let text = response
            .text()
            .await
            .map_err(|e| LlmError::Network(e.to_string()))?;

        match status {
            200..=299 => return Ok((status, text)),
            401 | 403 => return Err(LlmError::Auth),
            429 | 500..=599 => {
                if attempt >= options.max_retries {
                    if status == 429 {
                        return Err(LlmError::RateLimited(429));
                    }
                    return Ok((status, text));
                }
                attempt += 1;
                // backoff sederhana: 1s, 2s, 4s (tanpa dependensi tambahan)
                let wait = Duration::from_secs(1u64 << (attempt - 1).min(3));
                tracing::warn!(attempt, status, ?wait, "mencoba ulang permintaan LLM");
                tokio::time::sleep(wait).await;
            }
            _ => return Ok((status, text)),
        }
    }
}

impl OpenAiProvider {
    /// Kirim satu body ke penyedia, dengan percobaan ulang untuk 429/5xx.
    ///
    /// Dipisah dari `extract` supaya jalur teks dan jalur gambar memakai logika
    /// retry/penanganan status yang **sama** — kalau berbeda, perbandingan E4 akan
    /// mencampur pengaruh masukan dengan pengaruh kebijakan retry.
    async fn send(&self, body: Value) -> Result<ExtractionOutput, LlmError> {
        let started = std::time::Instant::now();
        let (status, text) = send_with_retry(&self.client, &self.options, || {
            self.client
                .post(&self.base_url)
                .bearer_auth(&self.api_key)
                .json(&body)
        })
        .await?;

        if !(200..=299).contains(&status) {
            return Err(LlmError::BadRequest {
                status,
                message: truncate(&text, 300),
            });
        }

        let parsed: Value = serde_json::from_str(&text).map_err(|e| LlmError::BadRequest {
            status,
            message: format!("jawaban bukan JSON: {e}"),
        })?;
        parse_openai_response(
            parsed,
            &self.provider_name,
            &self.model,
            started.elapsed().as_millis() as i64,
        )
    }
}

/// Ambil isi jawaban dari bentuk standar OpenAI.
fn parse_openai_response(
    parsed: Value,
    provider: &str,
    model_fallback: &str,
    latency_ms: i64,
) -> Result<ExtractionOutput, LlmError> {
    let content = parsed["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(LlmError::Empty)?
        .to_string();

    let finish_reason = parsed["choices"][0]["finish_reason"]
        .as_str()
        .map(str::to_string);

    let tokens = parsed["usage"]["total_tokens"].as_i64();

    Ok(ExtractionOutput {
        raw: crate::strip_code_fence(&content).to_string(),
        model: parsed["model"]
            .as_str()
            .unwrap_or(model_fallback)
            .to_string(),
        provider: provider.to_string(),
        tokens_used: tokens,
        latency_ms,
        finish_reason,
    })
}

// ---------------------------------------------------------------------------
// Gemini
// ---------------------------------------------------------------------------

pub struct GeminiProvider {
    api_key: String,
    model: String,
    options: LlmOptions,
    prompt: Option<PromptPair>,
    client: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(api_key: String, model: &str, options: LlmOptions) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(options.timeout_secs))
            .build()
            .unwrap_or_default();
        GeminiProvider {
            api_key,
            model: model.to_string(),
            options,
            prompt: None,
            client,
        }
    }

    pub fn with_prompt(mut self, prompt: PromptPair) -> Self {
        self.prompt = Some(prompt);
        self
    }

    fn endpoint(&self) -> String {
        // Kunci dikirim lewat header `x-goog-api-key`, bukan query string,
        // agar tidak tercatat di log proxy/URL.
        format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            self.model
        )
    }

    fn build_body(&self, ocr_text: &str) -> Value {
        let system = self
            .prompt
            .as_ref()
            .map(|p| p.system.clone())
            .unwrap_or_else(|| FALLBACK_SYSTEM.to_string());
        let user = match &self.prompt {
            Some(p) => p.render(ocr_text),
            None => format!("TEKS OCR:\n{ocr_text}"),
        };

        json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": [{ "role": "user", "parts": [{ "text": user }] }],
            "generationConfig": {
                "temperature": self.options.temperature,
                "maxOutputTokens": self.options.max_tokens,
                "responseMimeType": "application/json"
            }
        })
    }

    /// Body Gemini untuk masukan gambar (E4). Bentuk `inline_data` dipakai karena gambar
    /// dikirim bersama permintaan (tanpa upload terpisah / File API).
    fn build_vision_body(&self, mime: &str, data: &str) -> Value {
        let system = self
            .prompt
            .as_ref()
            .map(|p| p.system.clone())
            .unwrap_or_else(|| FALLBACK_SYSTEM.to_string());
        let user = match &self.prompt {
            Some(p) => p.render(""),
            None => "Baca Purchase Order pada gambar berikut.".to_string(),
        };

        json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": [{
                "role": "user",
                "parts": [
                    { "text": user },
                    { "inline_data": { "mime_type": mime, "data": data } }
                ]
            }],
            "generationConfig": {
                "temperature": self.options.temperature,
                "maxOutputTokens": self.options.max_tokens,
                "responseMimeType": "application/json"
            }
        })
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn name(&self) -> &str {
        "gemini"
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError> {
        let started = std::time::Instant::now();
        let body = self.build_body(ocr_text);

        // Retry + timeout yang sama dengan OpenAI (lihat `send_with_retry`).
        let (status, text) = send_with_retry(&self.client, &self.options, || {
            self.client
                .post(self.endpoint())
                .header("x-goog-api-key", &self.api_key)
                .json(&body)
        })
        .await?;

        if !(200..=299).contains(&status) {
            return Err(LlmError::BadRequest {
                status,
                message: truncate(&text, 300),
            });
        }

        let parsed: Value = serde_json::from_str(&text).map_err(|e| LlmError::BadRequest {
            status,
            message: format!("jawaban bukan JSON: {e}"),
        })?;

        let content = parsed["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or(LlmError::Empty)?;

        let finish_reason = parsed["candidates"][0]["finishReason"]
            .as_str()
            .map(str::to_string);

        Ok(ExtractionOutput {
            raw: crate::strip_code_fence(content).to_string(),
            model: self.model.clone(),
            provider: "gemini".to_string(),
            // Gemini tidak selalu mengirim usage; `totalTokenCount` opsional.
            tokens_used: parsed["usageMetadata"]["totalTokenCount"].as_i64(),
            latency_ms: started.elapsed().as_millis() as i64,
            finish_reason,
        })
    }

    async fn extract_image(&self, image: &[u8], _mime: &str) -> Result<ExtractionOutput, LlmError> {
        let mime = crate::multimodal::validate_image(image).map_err(|e| LlmError::BadRequest {
            status: 0,
            message: e,
        })?;
        let body = self.build_vision_body(mime, &crate::multimodal::base64_encode(image));

        let started = std::time::Instant::now();
        let (status, text) = send_with_retry(&self.client, &self.options, || {
            self.client
                .post(self.endpoint())
                .header("x-goog-api-key", &self.api_key)
                .json(&body)
        })
        .await?;

        if !(200..=299).contains(&status) {
            return Err(LlmError::BadRequest {
                status,
                message: truncate(&text, 300),
            });
        }

        let parsed: Value = serde_json::from_str(&text).map_err(|e| LlmError::BadRequest {
            status,
            message: format!("jawaban bukan JSON: {e}"),
        })?;

        let content = parsed["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or(LlmError::Empty)?;

        Ok(ExtractionOutput {
            raw: crate::strip_code_fence(content).to_string(),
            model: self.model.clone(),
            provider: "gemini".to_string(),
            tokens_used: parsed["usageMetadata"]["totalTokenCount"].as_i64(),
            latency_ms: started.elapsed().as_millis() as i64,
            finish_reason: parsed["candidates"][0]["finishReason"]
                .as_str()
                .map(str::to_string),
        })
    }
}

fn truncate(s: &str, limit: usize) -> String {
    let cleaned = s.trim();
    if cleaned.chars().count() <= limit {
        cleaned.to_string()
    } else {
        let cut: String = cleaned.chars().take(limit).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> OpenAiProvider {
        OpenAiProvider::new("sk-test".into(), "gpt-4o-mini", LlmOptions::default())
    }

    #[test]
    fn body_memaksa_json_dan_suhu_nol() {
        let body = provider().build_body("TEKS PO");
        assert_eq!(body["temperature"], 0.0);
        assert_eq!(body["response_format"]["type"], "json_object");
        assert_eq!(body["model"], "gpt-4o-mini");
        assert!(body["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("TEKS PO"));
    }

    #[test]
    fn body_memakai_prompt_dari_template() {
        let prompt = PromptPair {
            version: "v2".into(),
            system: "SISTEM KHUSUS".into(),
            user_template: "DATA:\n{{OCR_TEXT}}".into(),
        };
        let p = provider().with_prompt(prompt);
        let body = p.build_body("PO/2026/1");
        assert_eq!(body["messages"][0]["content"], "SISTEM KHUSUS");
        assert!(body["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("DATA:"));
    }

    #[test]
    fn parse_jawaban_openai_lengkap() {
        let parsed = json!({
            "model": "gpt-4o-mini-2024",
            "usage": { "total_tokens": 1234 },
            "choices": [{
                "message": { "content": "```json\n{\"po_number\":\"PO/2026/1\"}\n```" },
                "finish_reason": "stop"
            }]
        });
        let out = parse_openai_response(parsed, "openai", "gpt-4o-mini", 42).unwrap();
        assert_eq!(out.raw, "{\"po_number\":\"PO/2026/1\"}");
        assert_eq!(out.model, "gpt-4o-mini-2024");
        assert_eq!(out.tokens_used, Some(1234));
        assert_eq!(out.latency_ms, 42);
        assert!(!out.truncated());
    }

    #[test]
    fn body_vision_memuat_gambar_dan_tetap_json() {
        let uri = crate::multimodal::data_uri("image/png", b"foo");
        let body = provider().build_vision_body(&uri);
        // Bentuk jawaban harus tetap JSON: perbedaan E4 datang dari jenis masukan.
        assert_eq!(body["response_format"]["type"], "json_object");
        assert_eq!(body["messages"][1]["content"][1]["type"], "image_url");
        assert!(body["messages"][1]["content"][1]["image_url"]["url"]
            .as_str()
            .unwrap()
            .ends_with("base64,Zm9v"));
    }

    #[test]
    fn gemini_vision_memakai_inline_data() {
        let p = GeminiProvider::new("key".into(), "gemini-2.0-flash", LlmOptions::default());
        let body = p.build_vision_body("image/jpeg", "Zm9v");
        assert_eq!(
            body["contents"][0]["parts"][1]["inline_data"]["mime_type"],
            "image/jpeg"
        );
        assert_eq!(
            body["generationConfig"]["responseMimeType"],
            "application/json"
        );
    }

    #[test]
    fn mock_tidak_mengaku_bisa_membaca_gambar() {
        // Provider yang tidak mendukung vision harus menolak, bukan menjawab dari teks kosong.
        // Diuji lewat runtime Tokio kecil agar tidak perlu menambah dependensi uji.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime uji");
        let p = crate::mock::MockProvider::deterministic();
        let r = rt.block_on(p.extract_image(b"\x89PNG", "image/png"));
        assert!(matches!(r, Err(LlmError::Unsupported(_))));
    }

    #[test]
    fn parse_jawaban_kosong_menghasilkan_error_empty() {
        let parsed = json!({ "choices": [{ "message": { "content": "   " } }] });
        assert!(matches!(
            parse_openai_response(parsed, "openai", "m", 0),
            Err(LlmError::Empty)
        ));
    }

    #[test]
    fn parse_jawaban_terpotong_terdeteksi() {
        let parsed = json!({
            "choices": [{ "message": { "content": "{\"po_nu" }, "finish_reason": "length" }]
        });
        let out = parse_openai_response(parsed, "openai", "m", 1).unwrap();
        assert!(out.truncated());
    }

    #[test]
    fn gemini_body_memakai_system_instruction() {
        let p = GeminiProvider::new("k".into(), "gemini-2.0-flash", LlmOptions::default());
        let body = p.build_body("TEKS");
        assert_eq!(
            body["generationConfig"]["responseMimeType"],
            "application/json"
        );
        assert_eq!(body["generationConfig"]["temperature"], 0.0);
        assert!(body["systemInstruction"]["parts"][0]["text"].is_string());
        assert!(body["contents"][0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("TEKS"));
    }

    #[test]
    fn endpoint_gemini_tidak_memuat_api_key_di_url() {
        let p = GeminiProvider::new("RAHASIA".into(), "gemini-2.0-flash", LlmOptions::default());
        let url = p.endpoint();
        assert!(
            !url.contains("RAHASIA"),
            "API key tidak boleh ada di URL: {url}"
        );
        assert!(url.contains("generateContent"));
    }

    /// Timeout harus berlaku untuk **kedua** penyedia, bukan hanya OpenAI: server yang
    /// menerima koneksi tetapi tidak pernah menjawab tidak boleh menggantung pipeline.
    #[tokio::test]
    async fn permintaan_tanpa_jawaban_berhenti_karena_timeout() {
        use std::io::Read;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("port uji");
        let addr = listener.local_addr().expect("alamat uji");
        let handle = std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                // Baca permintaan lalu diam: tidak ada jawaban sampai klien menyerah.
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                std::thread::sleep(Duration::from_secs(3));
            }
        });

        let client = reqwest::Client::new(); // sengaja tanpa timeout bawaan
        let options = LlmOptions {
            timeout_secs: 1,
            max_retries: 0,
            ..LlmOptions::default()
        };
        let url = format!("http://{addr}/uji");
        let started = std::time::Instant::now();
        let hasil = send_with_retry(&client, &options, || client.post(&url)).await;

        let err = hasil.expect_err("permintaan tanpa jawaban harus gagal");
        assert!(
            matches!(err, LlmError::Network(_)),
            "galat harus Network, dapat {err:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout harus memotong jauh sebelum server menutup koneksi"
        );
        let _ = handle.join();
    }

    #[tokio::test]
    async fn koneksi_ditolak_menjadi_galat_jaringan() {
        // Port 1 hampir pasti tertutup di mesin uji: yang diuji adalah pemetaan galat,
        // bukan waktu tunggu.
        let client = reqwest::Client::new();
        let options = LlmOptions {
            max_retries: 0,
            ..LlmOptions::default()
        };
        let hasil =
            send_with_retry(&client, &options, || client.post("http://127.0.0.1:1/uji")).await;
        assert!(matches!(hasil, Err(LlmError::Network(_))));
    }

    #[test]
    fn truncate_membatasi_panjang() {
        assert_eq!(truncate("abc", 5), "abc");
        assert!(truncate(&"x".repeat(500), 10).chars().count() <= 11);
    }

    #[test]
    fn provider_kompatibel_memakai_nama_yang_benar() {
        let p = OpenAiProvider::compatible(
            "groq",
            "https://api.groq.com/openai/v1/chat/completions",
            "k".into(),
            "llama-3.3-70b-versatile",
            LlmOptions::default(),
        );
        assert_eq!(p.name(), "groq");
        assert_eq!(p.model(), "llama-3.3-70b-versatile");
    }
}
