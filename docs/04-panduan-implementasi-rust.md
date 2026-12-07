# 04 — Panduan Implementasi di Rust

> Kode di bawah adalah **kerangka yang sudah disesuaikan dengan skema di `db/schema.sql`**.
> Versi crate bisa bergeser — cek `cargo add` saat mulai. Prioritasnya: struktur & keputusan desain,
> bukan hafalan API.

## 1. Workspace

`Cargo.toml` (root):

```toml
[workspace]
resolver = "2"
members = ["crates/po-core", "crates/po-ingest", "crates/po-ocr",
           "crates/po-llm", "crates/po-db", "crates/po-app", "eval"]

[workspace.package]
edition = "2021"
license = "MIT"
version = "0.1.0"

[workspace.dependencies]
serde      = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror  = "1"
chrono     = { version = "0.4", features = ["serde"] }
tracing    = "0.1"
uuid       = { version = "1", features = ["v4", "serde"] }
```

Command harian:

```bash
cargo new --lib crates/po-core      # domain, tanpa I/O
cargo new --lib crates/po-ingest
cargo new --lib crates/po-ocr
cargo new --lib crates/po-llm
cargo new --lib crates/po-db
cargo new --bin crates/po-app
cargo new --bin eval
```

## 2. `po-core` — domain & aturan bisnis

```rust
// crates/po-core/src/money.rs
use serde::{Deserialize, Serialize};

/// Rupiah selalu bilangan bulat. Jangan pakai f64 untuk uang:
/// 0.1 + 0.2 != 0.3 akan merusak rekonsiliasi total PO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub struct Rupiah(pub i64);

impl Rupiah {
    pub fn same_value(&self, other: Rupiah, tolerance: i64) -> bool {
        (self.0 - other.0).abs() <= tolerance
    }
}

/// Normalisasi angka dari teks OCR: "Rp 1.250.000,00" -> 1_250_000
pub fn parse_rupiah(input: &str) -> Option<Rupiah> {
    let cleaned: String = input
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',' || *c == '-')
        .collect();
    if cleaned.is_empty() { return None; }

    let negative = cleaned.starts_with('-');
    let body: String = cleaned.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();

    // Heuristik pemisah: pemisah desimal = pemisah TERAKHIR, sisanya = ribuan.
    let (int_part, frac_part) = match (body.rfind('.'), body.rfind(',')) {
        (Some(d), Some(c)) if d > c => (&body[..d], Some(&body[d + 1..])),
        (_, Some(c)) => (&body[..c], Some(&body[c + 1..])),
        (Some(d), None) if body[d + 1..].len() == 3 && body.matches('.').count() > 1 => (&body[..d], None),
        (Some(d), None) if body[d + 1..].len() == 3 => (&body[..d], None),
        (Some(d), None) => (&body[..d], Some(&body[d + 1..])),
        (None, None) => (body.as_str(), None),
    };

    let digits: String = int_part.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut value: i64 = digits.parse().ok()?;
    if let Some(frac) = frac_part {
        let f: String = frac.chars().filter(|c| c.is_ascii_digit()).collect();
        if f.len() <= 2 {
            value = value * 100 + f.parse::<i64>().ok()?;
            value = (value + 50) / 100; // pembulatan ke rupiah terdekat
        }
    }
    Some(Rupiah(if negative { -value } else { value }))
}
```

```rust
// crates/po-core/src/schema.rs
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawExtraction {
    pub po_number: Option<String>,
    pub po_date: Option<String>,
    pub supplier: Option<SupplierRaw>,
    pub buyer: Option<BuyerRaw>,
    #[serde(default)]
    pub items: Vec<ItemRaw>,
    pub subtotal: Option<i64>,
    pub tax_rate: Option<f64>,
    pub tax_amount: Option<i64>,
    pub shipping: Option<i64>,
    pub discount: Option<i64>,
    pub total_amount: Option<i64>,
    pub currency: Option<String>,
    pub payment_terms: Option<String>,
    pub delivery_date: Option<String>,
    pub notes: Option<String>,
}
```

```rust
// crates/po-core/src/validate.rs
use crate::money::Rupiah;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity { Critical, Warning }

#[derive(Debug, Clone)]
pub struct Finding {
    pub code: &'static str,      // "V1".."V8"
    pub field: String,
    pub severity: Severity,
    pub message: String,
}

pub struct NormalizedPo { /* field final hasil normalisasi */ }

/// Gerbang wajib sebelum data menyentuh database.
pub fn validate(po: &NormalizedPo) -> Vec<Finding> {
    let mut f = Vec::new();

    // V5: subtotal harus sama dengan jumlah line_total
    let sum: i64 = po.items.iter().map(|i| i.line_total.0).sum();
    if !Rupiah(sum).same_value(po.subtotal, tol(&po.subtotal)) {
        f.push(Finding {
            code: "V5", field: "subtotal".into(), severity: Severity::Critical,
            message: format!("subtotal {} != jumlah item {}", po.subtotal.0, sum),
        });
    }

    // V7: total = subtotal + pajak + ongkir - diskon
    let expected = po.subtotal.0 + po.tax_amount.0 + po.shipping.0 - po.discount.0;
    if !Rupiah(expected).same_value(po.total_amount, tol(&po.total_amount)) {
        f.push(Finding {
            code: "V7", field: "total_amount".into(), severity: Severity::Critical,
            message: format!("total tertulis {} != perhitungan {}", po.total_amount.0, expected),
        });
    }
    f
}

fn tol(v: &Rupiah) -> i64 { std::cmp::max(1, (v.0 as f64 * 0.01) as i64) }
```

**Kenapa begini:** `po-core` murni fungsi → bisa diuji tanpa DB, tanpa API, tanpa Tesseract.
Ini juga yang membuat BAB 5 mudah: jalankan `cargo test` untuk ribuan kasus normalisasi.

## 3. `po-llm` — abstraksi provider (kunci agar tidak terkunci vendor)

```rust
// crates/po-llm/src/lib.rs
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("rate limited")] RateLimited,
    #[error("auth gagal: periksa API key")] Auth,
    #[error("output bukan JSON valid")] InvalidJson(String),
    #[error("jaringan: {0}")] Network(String),
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &'static str;
    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError>;
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ExtractionOutput {
    pub json: serde_json::Value,   // divalidasi jadi RawExtraction oleh pemanggil
    pub raw: String,
    pub tokens: Option<u32>,
    pub model: String,
}
```

```rust
// crates/po-llm/src/openai.rs
#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &'static str { "openai" }

    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError> {
        let body = serde_json::json!({
            "model": self.model,
            "temperature": 0.0,                 // WAJIB 0 untuk tugas ekstraksi
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": SYSTEM_PROMPT },
                { "role": "user", "content": format!("TEKS OCR:\n{ocr_text}") }
            ]
        });

        let resp = self.http.post(&self.base_url)
            .bearer_auth(&self.api_key)
            .json(&body)
            .send().await
            .map_err(|e| LlmError::Network(e.to_string()))?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(LlmError::Auth);
        }
        // let body: Value = resp.json().await.map_err(|e| LlmError::Network(e.to_string()))?;
        // let content = &body["choices"][0]["message"]["content"];
        // let raw = content.as_str().unwrap_or_default().to_string();
        // let json = serde_json::from_str(&raw).map_err(|_| LlmError::InvalidJson(raw.clone()))?;
        // Ok(ExtractionOutput { json, raw, tokens: None, model: self.model.clone() })
        todo!("lihat implementasi lengkap di Fase B")
    }
}
```

`MockProvider` (di `po-llm/src/mock.rs`) mengembalikan JSON dari fixture → **wajib ada** supaya
`cargo test` dan demo luring tidak butuh API key. Ini juga memungkinkan pengujian pipeline deterministik.

## 4. `po-ocr` — Tesseract

```rust
// crates/po-ocr/src/lib.rs
pub struct OcrResult {
    pub text: String,
    pub mean_confidence: f32,     // 0..100 dari Tesseract -> dinormalisasi ke 0..1
    pub words: Vec<Word>,         // untuk bbox highlight di halaman review
}

pub struct Word { pub text: String, pub conf: f32, pub bbox: (f32, f32, f32, f32) }

#[async_trait]
pub trait OcrEngine: Send + Sync {
    async fn recognize(&self, image_path: &Path) -> Result<OcrResult, OcrError>;
}
```

Implementasi Tesseract memakai `leptess` dan **dipanggil di `spawn_blocking`** karena
library native bersifat sinkron dan CPU-bound — ini detail penting untuk Axum (kalau tidak,
seluruh async runtime bisa macet).

```rust
let path = image_path.to_owned();
let res = tokio::task::spawn_blocking(move || -> Result<OcrResult, OcrError> {
    let mut lt = leptess::LepTess::new(Some(DATAPATH), "ind+eng")?;
    lt.set_image(&path)?;
    let text = lt.get_utf8_text()?;
    let hocr = lt.get_hocr_text(0)?;   // berisi bbox + x_wconf per kata
    Ok(OcrResult { text, mean_confidence: 0.0, words: parse_hocr(&hocr)? })
}).await??;
```

Catatan operasional: `TESSDATA_PREFIX` harus menunjuk folder berisi `ind.traineddata` & `eng.traineddata`;
tulis di README cara unduhnya (jangan commit file `.traineddata` ke repo).

## 5. `po-app` — Axum + Leptos

```rust
// crates/po-app/src/main.rs (kerangka)
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let cfg = Config::from_env()?;
    let db = po_db::connect(&cfg.database_url).await?;
    po_db::migrate(&db).await?;

    let state = AppState {
        db,
        ocr: Arc::new(TesseractEngine::new(&cfg.tessdata)?),
        llm: po_llm::from_config(&cfg.llm)?,   // "openai" | "gemini" | "groq" | "mock"
        storage: Arc::new(LocalStorage::new(&cfg.upload_dir)?),
    };

    let leptos_options = LeptosOptions::builder()
        .output_name("app").site_root("target/site").build();
    let routes = generate_route_list(App);

    let app = Router::new()
        .leptos_routes(&leptos_options, routes, {
            let state = state.clone();
            move || shell(leptos_options.clone(), state.clone())
        })
        .route("/api/pos/upload", post(upload_po))
        .route("/api/pos/:id/review", post(submit_review))
        .route("/api/jobs/:id", get(job_status))     // untuk polling progres
        .nest_service("/static", ServeDir::new("target/site"))
        .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

Handler upload (mencerminkan alur di `docs/02`):

```rust
async fn upload_po(
    State(st): State<AppState>,
    session: Session,                       // axum-extra
    mut multipart: Multipart,
) -> Result<Json<UploadResponse>, AppError> {
    let user = session.require_role(&["staf", "admin"])?;
    let file = read_single_file(&mut multipart, 10 * 1024 * 1024).await?;
    let sha = sha256_hex(&file.bytes);
    let rel = st.storage.save(&sha, &file.name, &file.bytes)?;

    let job_id = po_db::jobs::create(&st.db, &rel, &sha, user.id).await?;
    let st2 = st.clone();
    tokio::spawn(async move {                     // in-process queue (lihat docs/02 §3)
        if let Err(e) = pipeline::run(st2.clone(), job_id).await {
            po_db::jobs::fail(&st2.db, job_id, &e.to_string()).await.ok();
        }
    });

    Ok(Json(UploadResponse { job_id }))
}
```

Halaman review (Leptos) — pola *signal* per field:

```rust
#[component]
fn ReviewField(label: String, machine: String, confidence: f64) -> impl Into<String> {
    let (value, set_value) = create_signal(machine.clone());
    let cls = if confidence >= 0.85 { "badge ok" }
              else if confidence >= 0.60 { "badge warn" }
              else { "badge danger" };

    view! {
        <div class="field">
            <label>{label}</label>
            <input prop:value=value on:input=move |ev| set_value.set(event_target_value(&ev))/>
            <span class=cls>{format!("{:.0}%", confidence * 100.0)}</span>
            <button on:click=move |_| set_value.set(machine.clone())>"reset ke nilai mesin"</button>
        </div>
    }
}
```

Nilai `machine` yang dipertahankan terpisah dari `value` inilah yang membuat
**audit `machine_value` vs `final_value`** bisa diisi otomatis saat submit.

## 6. `eval` — biner pengukuran akurasi (BAB 5)

```bash
cargo run -p eval -- --dataset data/ground_truth --provider mock
```

Keluaran `eval/report.md` + `eval/metrics.csv` berisi per field: `TP/FP/FN, precision, recall, F1`,
`exact_match_rate`, `mean_confidence`, `latency_ms`. Skrip membandingkan nilai ternormalisasi
melawan ground truth, sehingga satu perintah menghasilkan tabel Bab 5 yang bisa diperbarui ulang.

## 7. Checklist kualitas kode (bisa dikutip di BAB 4)

- [ ] `po-core` bebas I/O, coverage unit test ≥ 80%
- [ ] Semua nominal uang `i64` rupiah (tidak ada `f64` uang)
- [ ] Tidak ada API key di kode/klien; hanya `env`
- [ ] Migrasi SQL versi (`migrations/0001_init.sql` …), bukan `ALTER` manual
- [ ] `tracing` untuk setiap tahap pipeline (durasi OCR, durasi LLM, token, biaya)
- [ ] `cargo clippy -- -D warnings` dan `cargo fmt --check` bersih
- [ ] `.gitignore`: `target/`, `data/uploads/`, `*.traineddata`, `.env`
