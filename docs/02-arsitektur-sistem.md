# 02 — Arsitektur Sistem

## 1. Gambaran Besar

```mermaid
flowchart LR
    subgraph Client["Browser (Leptos WASM)"]
        U1[Upload PO]
        U2[Review & Koreksi]
        U3[Daftar / Detail PO]
    end

    subgraph Server["po-app (Axum)"]
        A1[REST/Server Function]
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
| Web framework | **Axum 0.7** | Async, ringan, kompatibel Leptos SSR, ekosistem `tower` | Actix-web (juga baik, tapi integrasi Leptos lebih mulus di Axum) |
| Frontend | **Leptos 0.6 (SSR + hydrate)** | Fullstack Rust, komponen reaktif, SEO-friendly karena SSR | HTMX (lebih sederhana tapi kurang "modern" di mata penguji), React (dua bahasa) |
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
│   ├── po-ingest/            # PDF → image, hashing, deteksi tipe berkas
│   ├── po-ocr/               # trait OcrEngine + TesseractEngine + MockEngine
│   ├── po-llm/               # trait LlmProvider + OpenAi/Gemini/Groq + MockProvider
│   ├── po-db/                # sqlx models, repository, migrasi
│   └── po-app/               # Axum router, auth, job orchestration (binary utama)
├── web/                      # Leptos: komponen & halaman (SSR + hydrate)
├── migrations/               # SQL migrasi
├── data/                     # uploads, ground-truth (di-.gitignore)
├── eval/                     # biner evaluasi akurasi (BAB 5)
└── docs/
```

Aturan dependensi (penting agar kode rapi & mudah dijelaskan):

```
po-core  ←  po-ingest, po-ocr, po-llm, po-db, po-app
po-ocr   ←  po-app
po-llm   ←  po-app
po-db    ←  po-app
```

`po-core` **tidak boleh** bergantung pada crate lain di workspace, dan **tidak boleh** melakukan I/O.
Semua aturan bisnis PO (aritmatika, PPN, parsing tanggal Indonesia) hidup di sini → 100% testable.

## 5. Rancangan Antarmuka (halaman web)

| Halaman | Peran | Isi |
|---|---|---|
| `/login` | semua | Login (argon2 hash, session cookie) |
| `/dashboard` | semua | Statistik: PO bulan ini, menunggu review, akurasi rata-rata |
| `/po` | staf, admin | Tabel PO + filter status/tanggal/vendor |
| `/po/new` | staf | Upload berkas → progress OCR/LLM (polling/SSE) |
| `/po/:id/review` | staf | **Halaman kunci**: form 2 kolom (nilai mesin + confidence vs input koreksi), preview gambar dengan highlight bbox, tombol Approve/Reject |
| `/po/:id` | semua | Detail PO (read-only) + audit trail |
| `/suppliers` | admin | Master vendor (auto-suggest dari hasil ekstraksi) |
| `/settings` | admin | Pilih provider LLM, API key (terenkripsi), prompt template |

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
- **Keamanan:** API key LLM hanya di server (env var), tidak pernah dikirim ke browser
  (penting karena Leptos hydrate — jangan expose secret di komponen klien).
