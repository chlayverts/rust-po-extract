# rust-po-extract

Sistem administrasi pengadaan berbasis web dengan ekstraksi informasi Purchase Order
menggunakan **LLM + OCR**, ditulis dengan **Rust**.

![Rust](https://img.shields.io/badge/Rust-stable-000000?style=for-the-badge&logo=rust&logoColor=white) ![Tokio](https://img.shields.io/badge/Tokio-1.54.1-000000?style=for-the-badge&logo=tokio&logoColor=white) ![SQLite](https://img.shields.io/badge/SQLite-3.54-003B57?style=for-the-badge&logo=sqlite&logoColor=white) ![Docker Compose](https://img.shields.io/badge/Docker_Compose-v2-6172FF?style=for-the-badge&logo=docker&logoColor=white)

> IMPLEMENTASI LARGE LANGUAGE MODEL DAN OPTICAL CHARACTER RECOGNITION
> UNTUK EKSTRAKSI INFORMASI PURCHASE ORDER PADA SISTEM ADMINISTRASI PENGADAAN BERBASIS WEB

## Status

| Bagian | Status |
|---|---|
| Dokumen penjelasan judul + rencana | ✅ lengkap (`docs/01`–`06`) |
| Setup workspace Rust | ✅ 7 crate + konfigurasi |
| `po-core` (uang, tanggal ID, NPWP, validasi V1–V8, confidence) | ✅ + test unit |
| Database + migrasi + repository | ✅ terverifikasi (`db/app.db`) |
| Dataset sintetis 200 PO + ground truth (150 normal / 50 mendesak) | ✅ terverifikasi |
| CLI `po-app` (`migrate`, `seed`, `check`, `status`, `doctor`, `extract`) | ✅ |
| `po-ocr` (Tesseract opsional + mock) & `po-llm` (OpenAI/Gemini/Groq + mock) | ✅ kode |
| Pipeline ekstraksi + penyimpanan job/field/PO | ✅ |
| Biner `eval` (precision/recall/F1 per field, presisi auto-accept) | ✅ |
| Prioritas dokumen (`priority` + `priority_source`, migrasi 0003) | ✅ pipeline, web, CLI, API, E7 |
| Harness eksperimen E1–E6b + manifest + tafsir otomatis | ✅ kode + test lulus di CI |
| Uji ketahanan berkas (E6b) + pratinjau dokumen + antrean unggahan | ✅ kode |
| Web (Axum SSR + JSON API), auth sesi, RBAC, halaman review | ✅ kode; build + test lulus di CI |
| Antarmuka Leptos (WASM) | 🧪 **spike tersedia** — `spike/leptos/` (baca-saja, di luar workspace & CI). Belum dipromosikan: keputusan & lembar ukur di [`docs/16`](docs/16-keputusan-web-axum-ssr.md), [`docs/17`](docs/17-spike-leptos-wasm.md) |

## Mulai Cepat

```bash
make setup            # dependensi Python + .env
make dataset          # 200 dokumen PO sintetis + ground truth (150 normal / 50 mendesak)
make verify-all       # verifikasi dataset & database (tanpa Rust)

# Di GitHub: workflow `rust-ci` menjalankan toolchain sungguhan
#   cargo check --workspace --all-targets · cargo test per crate
#   eval run/compare/calibrate dengan provider mock · make verify-all
# Galat kompilasi muncul sebagai anotasi pada baris kode, bukan hanya di log.
cargo test --workspace                          # seluruh uji
cargo run -p po-app -- doctor                   # kesiapan lingkungan
cargo run -p po-app -- extract data/synthetic/documents/PO-0001/source.pdf --dry-run --json
cargo run -p eval -- --provider mock            # evaluasi akurasi (tanpa API key)
cargo run -p eval -- robustness                 # uji ketahanan berkas (E6b, tanpa API key)
cargo run -p eval -- compare --prompts v1,v2    # E2 (butuh provider sungguhan)

# aplikasi web
cargo run -p po-app -- migrate && cargo run -p po-app -- seed-synthetic
PO_PASSWORD='Rahasia123!' cargo run -p po-app -- create-user \
    --email admin@pengadaan.local --name Administrator --role admin
cargo run -p po-app -- serve                    # http://localhost:3000
```

Panduan lengkap: **[`docs/07-setup-dan-database.md`](docs/07-setup-dan-database.md)**

## Mulai dari sini

Baca **[`docs/README.md`](docs/README.md)** — berisi ringkasan penjelasan dan urutan dokumen.

| Dokumen | Isi |
|---|---|
| [`docs/00-mulai-cepat.md`](docs/00-mulai-cepat.md) | **Mulai cepat** per OS: Linux/macOS/Windows (WSL2, Docker, PowerShell), peta perintah, pemecahan masalah | Hari pertama, mesin baru |
| [`docs/01-analisis-judul.md`](docs/01-analisis-judul.md) | Bedah judul, rumusan masalah, batasan, kontribusi, pemetaan bab |
| [`docs/02-arsitektur-sistem.md`](docs/02-arsitektur-sistem.md) | Arsitektur, alur pipeline, keputusan teknis |
| [`docs/03-model-data-dan-validasi.md`](docs/03-model-data-dan-validasi.md) | Skema JSON PO, normalisasi, validasi V1–V8, confidence |
| [`docs/04-panduan-implementasi-rust.md`](docs/04-panduan-implementasi-rust.md) | Kerangka kode: crate, Axum (SSR + JSON API), Tesseract, LLM provider |
| [`docs/05-rencana-kerja.md`](docs/05-rencana-kerja.md) | Timeline 16 minggu, milestone, risiko |
| [`docs/06-pengujian-dan-evaluasi.md`](docs/06-pengujian-dan-evaluasi.md) | Dataset, eksperimen, metrik, uji SUS |
| [`db/schema.sql`](db/schema.sql) | DDL database |
| [`docs/07-setup-dan-database.md`](docs/07-setup-dan-database.md) | Setup dari nol, struktur database, verifikasi |
| [`docs/08-pipeline-ekstraksi.md`](docs/08-pipeline-ekstraksi.md) | Pipeline OCR→LLM→validasi, `extract`/`doctor`, `eval`, hasil pratinjau |
| [`docs/09-web-dan-ulasan.md`](docs/09-web-dan-ulasan.md) | Lapisan web, auth & RBAC, halaman review human-in-the-loop, batas keamanan |
| [`docs/10-eksperimen-dan-pratinjau.md`](docs/10-eksperimen-dan-pratinjau.md) | Harness E0–E6b, manifest percobaan, uji ketahanan, pratinjau dokumen, antrean unggahan |
| [`prompts/`](prompts/) | Prompt ekstraksi v1 & v2 (bahan eksperimen) |
| [`tools/dataset/`](tools/dataset/) | Generator dataset sintetis + verifikator |
| [`tools/db/`](tools/db/) | Pembangun & pemeriksa database SQLite |

## Mulai Cepat

Panduan per sistem operasi (Linux, macOS, Windows) beserta tabel perintah `make` ↔ perintah
mentah: **[`docs/00-mulai-cepat.md`](docs/00-mulai-cepat.md)**.

```bash
make setup && make setup-py && make dataset
cargo build --workspace
make db-reset && make migrate          # DB lewat migrasi Rust
PO_PASSWORD='GantiIni123!' make user
make serve                             # http://localhost:3000
```

Demo sidang tanpa internet: `make demo` (OCR/LLM mock, database terpisah `demo/demo.db`).

## Rencana Teknologi

| Lapisan | Pilihan |
|---|---|
| Bahasa | Rust (edition 2021) |
| Web | Axum 0.7 (SSR HTML + JSON API `/api/*`); **tanpa JS/WASM**. Leptos ditunda — keputusan & pemicu: [`docs/16`](docs/16-keputusan-web-axum-ssr.md) |
| OCR | Tesseract via `leptess` (`ind+eng`) |
| LLM | Cloud API melalui trait `LlmProvider` (OpenAI/Gemini/Groq + Mock) |
| Database | SQLite (dev) / PostgreSQL (opsional) via `sqlx` |
| Arsitektur | Cargo workspace: `po-core`, `po-db`, `po-auth`, `po-ocr`, `po-llm`, `po-app`, `eval` |

## Struktur Repo

```
crates/
├── po-core/     domain: uang, tanggal, NPWP, normalisasi, validasi, confidence  (tanpa I/O)
├── po-db/       sqlx: model, repository, migrasi
├── po-auth/     argon2id, sesi server-side, peran & hak akses
├── po-ocr/      OcrEngine: Tesseract (opsional) + mock, ekstraksi text-layer PDF
├── po-llm/      LlmProvider: OpenAI/Gemini/Groq + mock, loader prompt
├── po-app/      binary: CLI (migrate/seed/extract/serve/create-user) + lapisan web
└── eval/        biner evaluasi akurasi (+ metrik per field)
db/              schema.sql (DDL baca-manusia), seed.sql, app.db (dibangun)
migrations/      migrasi bernomor untuk sqlx
data/
├── synthetic/   dataset sintetis (dibangun; tidak di-commit)
└── ground_truth/  dokumen asli dianonimkan (kosong, diisi manual)
tools/
├── dataset/     build.py (generator), verify.py (pemeriksa), render_po.py
└── db/          init_sqlite.py (bangun + verifikasi DB)
prompts/         prompt v1 & v2
docs/            dokumen penjelasan & rencana
```

## Prasyarat (di laptop Anda, bukan di sandbox)

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cargo install sqlx-cli   # tanpa `--locked`: sqlx 0.9 tidak lagi menyertakan Cargo.lock
# Tidak perlu target wasm32 / cargo-leptos / trunk: UI adalah HTML dari server (Axum),
# Leptos ditunda — lihat docs/16-keputusan-web-axum-ssr.md

# Tesseract + data bahasa Indonesia
# Ubuntu/Debian:
sudo apt install tesseract-ocr tesseract-ocr-ind libtesseract-dev libleptonica-dev clang
# macOS:
brew install tesseract tesseract-lang
# Windows: gunakan WSL2 atau installer UB-Mannheim, lalu set TESSDATA_PREFIX
```

## Lisensi

MIT (dapat diubah sesuai ketentuan kampus).
