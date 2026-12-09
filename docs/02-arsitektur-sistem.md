# 02 — Arsitektur Sistem

## 1. Gambaran Besar

```mermaid
flowchart LR
    subgraph Client["Browser (HTML dari server, tanpa JS)"]
        U1[Upload PO]
        U2[Review & Koreksi]
        U3[Daftar / Detail PO]
    end

    subgraph Server["po-app (Axum 0.7)"]
        A1[Router: halaman HTML + JSON API]
        A2[Job Queue]
        A3[Auth & RBAC]
    end

    subgraph Pipeline["Extraction Pipeline"]
        P1[po-ingest<br/>PDF → Image]
        P2[po-ocr<br/>Tesseract]
        P3[po-llm<br/>LLM Provider]
        P4[po-core<br/>Validasi + Normalisasi]
        P5[Confidence Scorer]
    end

    subgraph Data["Penyimpanan"]
        D1[(SQLite/PostgreSQL)]
        D2[(File Storage<br/>berkas asli & anotasi)]
    end

    EXT[LLM Cloud API<br/>OpenAI / Gemini / Groq]
    TESS[(Tesseract + traineddata ind)]

    U1 --> A1 --> A2 --> P1 --> P2 --> P3 --> P4 --> P5 --> D1
    P3 <--> EXT
    P2 <--> TESS
    P1 --> D2
    A1 --> D1
    U2 --> A1
    U3 --> A1
```

## 2. Alur Pemrosesan (happy path + failure path)

```
[1] Upload (PDF/JPG/PNG, maks 10 MB)
        │
        ▼
[2] Simpan berkas asli → hitung SHA-256 (deteksi duplikat) → buat extraction_job(status=queued)
        │
        ▼
[3] Ingest: PDF? → render halaman 300 DPI (pdfium/pdftoppm) → PNG
             Gambar? → pakai langsung
        │
        ▼
[4] Preprocessing: grayscale → deskew → adaptive threshold → (opsional) crop tabel
        │
        ▼
[5] OCR Tesseract (lang=ind+eng, psm=6, oem=1) → teks + bounding box per kata
        │
        ├── teks < 40 karakter? → job(status=failed, "OCR gagal / dokumen buram") → [10]
        ▼
[6] LLM ekstraksi (temperature=0, JSON mode) dengan schema ketat → RawExtraction
        │
        ├── JSON tidak valid? → retry 1x dengan "repair prompt" → gagal? → review manual
        ▼
[7] po-core: normalisasi (tanggal, angka "1.500.000,00" → 1500000, unit, NPWP)
        │
        ▼
[8] Validasi V1..V7 + hitung confidence per field
        │
        ├── semua skor ≥ 0.85 & validasi lolos → status=auto_accepted
        ├── ada yang < 0.85 → status=needs_review
        └── validasi kritis gagal (total meleset > 1%) → status=needs_review (flag merah)
        │
        ▼
[9] Simpan draft PO + extraction_fields (nilai mesin, confidence, bbox sumber)
        │
        ▼
[10] Operator buka halaman Review → koreksi → Approve
        │
        ▼
[11] Finalisasi: simpan PO final, catat audit (nilai mesin vs final), update master supplier
```

Prinsip: **setiap tahap idempoten dan bisa diulang** (tombol "Proses Ulang" dengan model/prompt
berbeda), hasil tiap tahap disimpan agar bisa dianalisis di BAB 5.

## 3. Keputusan Teknis & Alasannya

| Keputusan | Pilihan | Alasan | Alternatif yang ditolak |
|---|---|---|---|
| Bahasa | **Rust** (edition 2021) | Satu binary, memori kecil, aman; nilai tambah rekayasa | Python (umum, tapi deployment & performa lebih berat) |
| Web framework | **Axum 0.7** (`0.7.9` terpasang) | Async, ringan, ekosistem `tower`; satu binary tanpa runtime tambahan | Actix-web (setara; Axum lebih dekat ke `hyper`/`tower` yang sudah dipakai) |
| Antarmuka | **SSR HTML dari server** (`templates.rs`) + **JSON API** `/api/*`; **tanpa JS/WASM** | Formulir HTML tetap berfungsi tanpa JavaScript, CSP ketat (`script-src 'none'`), uji e2e cukup dengan `curl` | Leptos SSR (menulis ulang ±4 k baris), Leptos WASM (melonggarkan CSP, butuh `trunk`/`wasm-bindgen`, e2e harus Playwright) — **ditunda**, lihat [`docs/16`](16-keputusan-web-axum-ssr.md) |
| OCR | **Tesseract via `leptess`** | Gratis, offline, native Rust binding, tersedia `ind.traineddata` | PaddleOCR (akurasi tabel lebih baik, tapi butuh sidecar Python), Cloud OCR (biaya + internet) |
| LLM | **Cloud API dengan trait `LlmProvider`** | Kualitas JSON terbaik, tanpa GPU; abstraksi agar bisa ganti provider saat sidang | Lokal (butuh 8–16 GB RAM, lambat), tanpa abstraksi (terkunci 1 vendor) |
| DB | **SQLite (dev) → PostgreSQL (produksi opsional)** via `sqlx` | Mudah dibawa saat demo; `sqlx` compile-time query check | ORM berat (Diesel) — `sqlx` lebih transparan untuk skripsi |
| Antrian job | **`tokio::spawn` + tabel `extraction_jobs`** (in-process) | Cukup untuk single-user demo, jauh lebih sederhana | Redis/RabbitMQ (over-engineering), Celery setara |
| Penyimpanan berkas | **Lokal `data/uploads/`**, abstraksi `Storage` | Sederhana; bisa diganti S3 nanti | S3/MinIO (belum perlu) |
| Validasi skema | **`serde` + validator manual** | Kontrol penuh untuk aturan bisnis PO | `jsonschema` crate (bagus, tapi aturan aritmatika tetap manual) |

## 4. Rancangan Crate (Cargo Workspace)

```
rust-po-extract/
├── Cargo.toml                # [workspace]
├── crates/
│   ├── po-core/              # domain + skema + validasi (TANPA I/O, mudah di-unit-test)
│   ├── po-ocr/               # trait OcrEngine + TesseractEngine + MockEngine
│   ├── po-llm/               # trait LlmProvider + OpenAi/Gemini/Groq + MockProvider
│   ├── po-db/                # sqlx models, repository, migrasi
│   ├── po-auth/              # argon2id, sesi server-side, peran & hak akses
│   └── po-app/               # Axum 0.7: router, handler HTML + JSON API, auth, orkestrasi job
│       └── src/web/          # templates.rs (HTML + esc), handlers/, auth_mw.rs, server.rs
├── eval/                     # biner evaluasi akurasi (BAB 5)
├── migrations/               # SQL migrasi
├── static/                   # (di po-app) app.css — satu-satunya aset klien
├── data/                     # uploads, ground-truth (di-.gitignore)
└── docs/
```

Aturan dependensi (penting agar kode rapi & mudah dijelaskan):

```
po-core  ←  po-ocr, po-llm, po-db, po-app, po-auth, eval
po-ocr   ←  po-app
po-auth  ←  po-app
po-llm   ←  po-app
po-db    ←  po-app
```

`po-core` **tidak boleh** bergantung pada crate lain di workspace, dan **tidak boleh** melakukan I/O.
Semua aturan bisnis PO (aritmatika, PPN, parsing tanggal Indonesia) hidup di sini → 100% testable.

## 5. Rancangan Antarmuka (halaman web)

| Halaman | Rute | Peran | Status | Isi |
|---|---|---|---|---|
| Dasbor | `/` | semua | ✅ ada | Statistik: PO masuk, menunggu review, prioritas mendesak |
| Login | `/login` | semua | ✅ ada | argon2id, cookie sesi `HttpOnly`, pembatas percobaan login |
| Daftar PO | `/po` | staf, admin | ✅ ada | Tabel PO + filter status/prioritas |
| Detail PO | `/po/:id` | semua | ✅ ada | Nilai final, audit trail, tautan berkas asli |
| Review | `/po/:id/review` | staf | ✅ ada | **Halaman kunci**: form 2 kolom (nilai mesin + confidence vs koreksi), badge keyakinan, Approve/Reject |
| Berkas asli | `/po/:id/document` | staf | ✅ ada | Gambar/PDF + kotak bbox hasil OCR |
| Unggah | `/upload` | staf | ✅ ada | Berkas → SHA-256 → job `queued` (ekstraksi lewat antrean) |
| Master vendor | `/suppliers` | admin | ⬜ rencana | Auto-suggest vendor dari hasil ekstraksi |
| Pengaturan | `/settings` | admin | ⬜ rencana | Pilih provider LLM, prompt template |

Catatan: halaman reaktif (drag bbox, sortir tanpa reload) **tidak** ada pada tahap ini —
keputusan dan pemicunya ada di [`docs/16`](16-keputusan-web-axum-ssr.md).

`/po/:id/review` adalah **bukti human-in-the-loop** untuk BAB 4 — rancang tampilannya dengan
screenshot yang layak masuk skripsi (confidence badge hijau/kuning/merah, selisih aritmatika
ditampilkan eksplisit).

## 6. Deployment

- **Demo sidang:** `cargo run -p po-app` di laptop, SQLite, Tesseract terinstal → `http://localhost:3000`.
- **Opsional online:** VPS + Docker (`Dockerfile` multi-stage, image akhir berisi Tesseract +
  `ind.traineddata`), reverse proxy Caddy/Nginx.
- **Catatan:** Vercel **kurang cocok** untuk aplikasi ini karena butuh proses server jangka panjang
  (Axum + Tesseract native) — bukan platform serverless. Jika tetap ingin ada halaman "profil
  proyek" publik, bisa dideploy terpisah, tapi sistem utamanya di VPS/container.
- **Keamanan:** API key LLM hanya di server (env var), tidak pernah dikirim ke browser.
  Karena tidak ada JavaScript di halaman, tidak ada bundel klien yang bisa membocorkan
  variabel lingkungan; CSP `script-src 'none'` tetap berlaku ketat.
