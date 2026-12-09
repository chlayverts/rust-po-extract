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
version = "0.2.0"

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

## 5. `po-app` — Axum 0.7: HTML dari server + JSON API

Bentuk yang **dipakai** di repo (bukan rancangan): router kecil di `src/web/mod.rs`,
handler yang mengembalikan `Html<String>`, dan semua HTML disusun fungsi biasa di
`src/web/templates.rs` dengan `esc()` wajib untuk setiap nilai dinamis.
Keputusan ini beserta alasannya: [`docs/16`](16-keputusan-web-axum-ssr.md).

```rust
// crates/po-app/src/web/mod.rs — `router_dengan_static()` (diringkas, urutan layer apa adanya)
Router::new()
    // halaman (SSR)
    .route("/", get(handlers::dashboard::dashboard))
    .route("/login", get(auth::login_form).post(auth::login_submit))
    .route("/po", get(handlers::po_list::po_list))
    .route("/po/:id/review", get(review::review_form).post(review::review_submit))
    .route("/po/:id/approve", post(review::approve))
    .route("/upload", get(upload::upload_form).post(upload::upload_submit))
    // JSON API — kontrak untuk integrasi / klien masa depan
    .route("/api/pos", get(api::list_pos))
    .nest_service("/static", ServeDir::new(dir))
    .layer(DefaultBodyLimit::max(body_limit()))          // batas milik aplikasi (E6)
    .layer(middleware::from_fn(tampilkan_galat_axum))    // galat Axum → bentuk aplikasi
    .layer(middleware::from_fn(csrf_guard))              // POST wajib dari asal yang sama
    .layer(middleware::from_fn(header_keamanan))         // CSP, X-Frame-Options, dll.
    .layer(middleware::from_fn_with_state(state.clone(), auth_mw::load_session))
    .with_state(state);
```

Upload — handler **tidak** mengekstrak di dalam request, juga tidak membuat baris PO.
Berkas disimpan dengan nama hash, baris `attachments` tunggal per SHA-256, lalu operator
menjalankan antrean:

```rust
pub async fn upload_submit(
    State(state): State<AppState>,
    CurrentUser(sess): CurrentUser,
    mut multipart: Multipart,
) -> Result<Response, WebError> {
    let sess = sess.ok_or(WebError::Unauthorized)?;
    sess.require_write()?;                                  // RBAC: staf/admin
    // ... ekstensi diizinkan, isi berkas diperiksa lewat po_core::robustness::precheck_bytes ...
    let sha = crate::pipeline::sha256_hex(&bytes);
    let stored = format!("{sha}.{ext}");                     // duplikat isi = berkas sama
    // ... tulis dengan create_new(true), lalu INSERT/lengkapi baris `attachments` ...
    Ok(Html(layout("Berkas diterima", Some(&view), "upload", &body)))
}
```

Halaman review — pola yang **dipakai** (`handlers/review.rs`, `field_row`): nilai mesin dan
nilai final berdampingan, sehingga audit "apa kata mesin vs apa kata manusia" terisi otomatis
saat submit:

```rust
fn field_row(fields: &[ExtractionFieldRow], name: &str, label: &str, current: &str) -> String {
    let machine = fields.iter().find(|f| f.field_path == name);
    // Kolom "nilai mesin" hanya muncul bila field ini punya hasil ekstraksi.
    if let Some(f) = machine {
        out.push_str(&format!("<span class=\"mval\">{}</span>", esc(normalized)));
        out.push_str(&confidence_badge(f.confidence));       // hijau / kuning / merah
        // ... flag validasi, penanda "dikoreksi" bila nilai mesin ≠ nilai final ...
    }
    // lalu <input name="f_{name}" value="{current}"> — nilai final yang bisa disunting
    out
}
```

### 5.1 Batas yang disengaja

- Tidak ada JavaScript, WASM, atau hidrasi: formulir tetap berfungsi apa pun keadaan peramban.
- Koreksi butuh submit (satu klik) — bukan penyuntingan langsung di atas gambar.
- Interaksi lebih kaya (drag bbox, sortir tanpa reload) ditunda; pemicu dan rencana
  pembukaannya ada di [`docs/16`](16-keputusan-web-axum-ssr.md) §5–§6.

## 6. `eval` — biner pengukuran akurasi (BAB 5)

```bash
cargo run -p eval -- --dataset data/ground_truth --provider mock
```

Keluaran `eval/report.md` + `eval/metrics.csv` berisi per field: `TP/FP/FN, precision, recall, F1`,
`exact_match_rate`, `mean_confidence`, `latency_ms`. Skrip membandingkan nilai ternormalisasi
melawan ground truth, sehingga satu perintah menghasilkan tabel Bab 5 yang bisa diperbarui ulang.

## 7. Checklist kualitas kode (bisa dikutip di BAB 4)

Checklist tanpa cara pembuktian hanyalah harapan. Karena itu setiap butir di bawah
menyebut **alat** yang membuktikannya dan **status** yang sebenarnya — bukan tanda centang
yang dipasang karena "sepertinya sudah".

| Butir | Dibuktikan oleh | Status |
|---|---|---|
| `po-core` bebas I/O | `crates/po-core/Cargo.toml` hanya memakai `serde`, `serde_json`, `chrono`, `thiserror` — tidak ada `tokio`/`reqwest`/`sqlx` | ✅ terverifikasi (dibaca dari manifes) |
| Semua nominal uang `i64` rupiah | tipe `Rupiah(pub i64)` di `crates/po-core/src/money.rs`; `grep -rn "f64" crates/` → 133 kemunculan, **tidak satu pun** pada nominal (semuanya keyakinan, geometri halaman PDF, atau kuantitas) | ✅ terverifikasi |
| Cakupan `po-core` ≥ 80 % | job `cakupan uji (cargo-llvm-cov)`, rincian per berkas dikirim sebagai anotasi | ✅ terverifikasi — **seluruh berkas `po-core` ≥ 81,3 %** (terendah `schema.rs` 81,33 %; `money.rs`, `normalize.rs`, `npwp.rs`, `robustness.rs`, `supplier_match.rs` 100 %). Total workspace 73,0 % baris |
| Tidak ada API key di kode | `make deploy-verify` + `cargo run -p po-app -- doctor` memeriksa `env` | ✅ terverifikasi |
| Migrasi SQL berversi | `migrations/` bernomor + `_sqlx_migrations` diperiksa saat serve | ✅ terverifikasi |
| `tracing` di setiap tahap pipeline | blok `tracing` pada OCR, LLM, dan antrean; durasi/token tercatat di `extraction_jobs` | ✅ terverifikasi (dibaca dari kode) |
| `cargo fmt --check` bersih | job `lint` → **memblokir**; anotasi `cargo fmt: bersih (0 berkas perlu diformat)` | ✅ **bersih** sejak 2026-12-08: 48 berkas diformat lewat workflow `format` (PR #16), lalu job dijadikan memblokir |
| `cargo clippy -D warnings` bersih | job `lint` → **memblokir**; anotasi `cargo clippy: exit 0, 0 baris warning/error` | ✅ **0 peringatan** sejak 2026-12-08 (dari 73), lalu job dijadikan memblokir dengan `-D warnings` |
| `.gitignore` menutupi berkas rahasia | `data/uploads/`, `*.traineddata`, `.env`, `data/synthetic/` | ✅ terverifikasi |

> **Status aturan ini (2026-12-08):** `fmt` **dan** `clippy` sama-sama memblokir, dan keduanya
> menjadi memblokir **setelah** keadaannya bersih — fmt: 48 berkas → 0; clippy: 73 peringatan
> → 0. Urutan itu disengaja: aturan yang ditegakkan sebelum bersih hanya akan memerahkan semua
> PR, lalu orang mematikan aturannya.
>
> Konsekuensinya diukur, bukan diasumsikan: pada 2026-12-07 clippy keluar dengan **73 baris
> peringatan**, dan `cargo fmt --check` melaporkan **48 dari 55 berkas** belum sesuai format
> (290 potongan). Langkah
> menuju "memblokir" karena itu bukan menghapus `-D warnings`, melainkan **membereskan
> peringatan dan format lebih dulu**, lalu mengubah job menjadi memblokir dalam commit
> tersendiri. Menulis "clippy bersih / fmt bersih" sekarang akan menjadi klaim palsu.

### 7.1 Reproduksibilitas dataset (penting untuk BAB 5)

Dataset sintetis **tidak reproducible byte-per-byte**, dan itu bukan bug yang disembunyikan:

- PDF menyimpan tanggal pembuatan, dan `manifest.json` mencatat waktu build. Membangun ulang
  dataset dengan lingkungan yang **sama persis** tetap menghasilkan 88 `source.pdf` + 1
  `manifest.json` yang berbeda hash-nya (diukur 2026-12-07: 89 dari 602 berkas).
- Yang **identik** adalah isinya: seluruh PNG `*.png` (gambar hasil render) hash-nya sama
  antara Pillow 12.3 dan 13.0 — jadi pembaruan Pillow tidak mengubah tampilan dokumen.

Karena itu:
- Verifikasi dataset memeriksa **aritmatika, kelengkapan, dan aturan V1–V8** (`make dataset-verify`),
  bukan checksum berkas.
- `manifest.json` kini merekam **versi library** yang dipakai (`pillow`, `pypdf`, `reportlab`,
  versi Python). Sebelumnya pertanyaan "dataset ini dibangun dengan versi apa?" tidak bisa
  dijawab, karena `tools/requirements.txt` memakai batas bawah (`>=`), bukan versi terkunci.
- Bila kelak dibutuhkan reproduksibilitas byte, jalurnya jelas: matikan timestamp PDF dan
  buang waktu build dari manifest — bukan dengan menghapus pemeriksaan.
