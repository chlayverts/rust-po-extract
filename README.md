# rust-po-extract

Sistem administrasi pengadaan berbasis web dengan ekstraksi informasi Purchase Order
menggunakan **LLM + OCR**, ditulis dengan **Rust**.

> **Judul skripsi:** IMPLEMENTASI LARGE LANGUAGE MODEL DAN OPTICAL CHARACTER RECOGNITION
> UNTUK EKSTRAKSI INFORMASI PURCHASE ORDER PADA SISTEM ADMINISTRASI PENGADAAN BERBASIS WEB
>
> Luhur Pangestu — NIM 231011403115 — Teknik Informatika, Fakultas Ilmu Komputer,
> Universitas Pamulang. SK: SKR/20261/2026/87614446972 (26 November 2026).

## Status

Tahap **perencanaan**. Dokumen penjelasan judul dan rencana pengerjaan sudah lengkap;
kode belum di-scaffold.

## Mulai dari sini

Baca **[`docs/README.md`](docs/README.md)** — berisi ringkasan penjelasan dan urutan dokumen.

| Dokumen | Isi |
|---|---|
| [`docs/01-analisis-judul.md`](docs/01-analisis-judul.md) | Bedah judul, rumusan masalah, batasan, kontribusi, pemetaan bab |
| [`docs/02-arsitektur-sistem.md`](docs/02-arsitektur-sistem.md) | Arsitektur, alur pipeline, keputusan teknis |
| [`docs/03-model-data-dan-validasi.md`](docs/03-model-data-dan-validasi.md) | Skema JSON PO, normalisasi, validasi V1–V8, confidence |
| [`docs/04-panduan-implementasi-rust.md`](docs/04-panduan-implementasi-rust.md) | Kerangka kode: crate, Axum, Leptos, Tesseract, LLM provider |
| [`docs/05-rencana-kerja.md`](docs/05-rencana-kerja.md) | Timeline 16 minggu, milestone, risiko |
| [`docs/06-pengujian-dan-evaluasi.md`](docs/06-pengujian-dan-evaluasi.md) | Dataset, eksperimen, metrik, uji SUS |
| [`db/schema.sql`](db/schema.sql) | DDL database |
| [`prompts/`](prompts/) | Prompt ekstraksi v1 & v2 (bahan eksperimen) |

## Rencana Teknologi

| Lapisan | Pilihan |
|---|---|
| Bahasa | Rust (edition 2021) |
| Web | Axum 0.7 + Leptos 0.6 (SSR + hydrate) |
| OCR | Tesseract via `leptess` (`ind+eng`) |
| LLM | Cloud API melalui trait `LlmProvider` (OpenAI/Gemini/Groq + Mock) |
| Database | SQLite (dev) / PostgreSQL (opsional) via `sqlx` |
| Arsitektur | Cargo workspace: `po-core`, `po-ingest`, `po-ocr`, `po-llm`, `po-db`, `po-app`, `eval` |

## Prasyarat (di laptop Anda, bukan di sandbox)

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add wasm32-unknown-unknown
cargo install cargo-leptos trunk
cargo install --locked sqlx-cli

# Tesseract + data bahasa Indonesia
# Ubuntu/Debian:
sudo apt install tesseract-ocr tesseract-ocr-ind libtesseract-dev libleptonica-dev clang
# macOS:
brew install tesseract tesseract-lang
# Windows: gunakan WSL2 atau installer UB-Mannheim, lalu set TESSDATA_PREFIX
```

## Lisensi

MIT (dapat diubah sesuai ketentuan kampus).
