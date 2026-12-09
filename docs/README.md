# Ringkasan: Penjelasan Judul & Rencana Pengerjaan (Rust)

Dokumen utama untuk memulai skripsi:

> **"IMPLEMENTASI LARGE LANGUAGE MODEL DAN OPTICAL CHARACTER RECOGNITION UNTUK EKSTRAKSI
> INFORMASI PURCHASE ORDER PADA SISTEM ADMINISTRASI PENGADAAN BERBASIS WEB"**

Dokumen ini adalah pintu masuk. Bacalah berurutan sesuai nomor file.

## Isi Dokumen

| File | Isi | Kapan dipakai |
|---|---|---|
| [`docs/00-mulai-cepat.md`](00-mulai-cepat.md) | **Mulai cepat per OS** (Linux, macOS, Windows/WSL2/Docker): prasyarat, urutan perintah, peta `make` ↔ perintah mentah, tabel masalah-umum | Hari pertama di mesin baru |
| [`docs/01-analisis-judul.md`](01-analisis-judul.md) | Bedah judul, latar belakang, rumusan masalah, tujuan, batasan, kontribusi, pemetaan BAB 1–6 | Sekarang — dasar diskusi dengan dosen |
| [`docs/02-arsitektur-sistem.md`](02-arsitektur-sistem.md) | Arsitektur, diagram alur pipeline, keputusan teknis + alasannya, rancangan crate & halaman | Sebelum menulis kode & BAB 3 |
| [`docs/03-model-data-dan-validasi.md`](03-model-data-dan-validasi.md) | Skema JSON PO, aturan normalisasi, validasi V1–V8, rumus confidence, pencocokan supplier | Saat menulis BAB 3 & modul `po-core` |
| [`docs/04-panduan-implementasi-rust.md`](04-panduan-implementasi-rust.md) | Kerangka kode Rust: workspace, `po-core`, `po-llm`, `po-ocr`, Axum (SSR + JSON API), biner `eval` | Saat coding (BAB 4) |
| [`docs/05-rencana-kerja.md`](05-rencana-kerja.md) | Timeline 16 minggu, milestone, urutan ticket, risiko & mitigasi, Definition of Done | Setiap minggu |
| [`docs/06-pengujian-dan-evaluasi.md`](06-pengujian-dan-evaluasi.md) | Dataset, 6 eksperimen, metrik, taksonomi error, uji SUS, uji ketahanan | Mulai minggu 3 & intensif minggu 11–14 |
| [`docs/07-setup-dan-database.md`](07-setup-dan-database.md) | Pemasangan Rust/Tesseract/Poppler, konfigurasi `.env`, perintah database | Saat menyiapkan laptop |
| [`docs/08-pipeline-ekstraksi.md`](08-pipeline-ekstraksi.md) | Alur OCR → LLM → validasi, perintah CLI, hasil pratinjau, batas eksperimen | Saat menjalankan & menulis BAB 4–5 |
| [`docs/09-web-dan-ulasan.md`](09-web-dan-ulasan.md) | Lapisan web Axum (SSR + JSON API), auth sesi & RBAC, halaman review human-in-the-loop, batas keamanan | Saat membangun/menunjukkan sistem & BAB 4 |
| [`docs/10-eksperimen-dan-pratinjau.md`](10-eksperimen-dan-pratinjau.md) | Harness eksperimen E0–E6b + manifest, uji ketahanan berkas, pratinjau dokumen di halaman review, antrean unggahan | Saat menjalankan eksperimen & menulis BAB 5 |
| [`docs/11-bahan-bab4-bab5.md`](11-bahan-bab4-bab5.md) | Kerangka penulisan BAB 4–5: pembagian isi, sumber tiap angka, alur `make bab5`, jawaban pertanyaan penguji | Saat mulai menulis BAB 4–5 |
| [`docs/bab5/`](bab5/bab5-bahan.md) | **Dibangkitkan** oleh `make bab5` dari keluaran `eval`: tabel metrik, rekap percobaan, kondisi lingkungan, keterbatasan, daftar gambar | Setelah menjalankan percobaan |
| [`docs/12-panduan-demo-sidang.md`](12-panduan-demo-sidang.md) | Panduan demo 10 menit: satu perintah penyiapan, alur cerita per menit, jawaban pertanyaan penguji, rencana bila gagal | H-1 dan hari sidang |
| [`AGENTS.md`](../AGENTS.md) | Aturan main untuk agen koding: human-in-the-loop, uang i64, angka resmi dari `eval`, batas sandbox | Sebelum agen menyentuh kode |
| [`docs/agents/`](agents/issue-tracker.md) | Konfigurasi skill engineering: tracker GitHub, label triage, letak dokumen domain | Saat memakai skill `/triage`, `/to-tickets`, `/code-review` |
| [`docs/14-deploy.md`](14-deploy.md) | Ke mana aplikasi ini cocok: laptop (wajib), VPS+Docker (online), kenapa bukan Vercel/Supabase; urutan kerja compose + Caddy + cadangan, dan yang masih terbuka | Saat ditanya "deploy ke mana" |
| [`docs/13-ringkasan-sesi.md`](13-ringkasan-sesi.md) | Ringkasan terbaru: apa yang selesai, tiga bug yang ditemukan dari tangkapan layar, yang belum, kondisi CI | Sebelum melanjutkan kerja |
| [`docs/18-kontrak-api-json.md`](18-kontrak-api-json.md) | **Kontrak `/api/*`**: rute, bentuk galat, tiga keputusan bentuk data, dan cara dijaga otomatis (`make api-validate`) | Saat membangun klien/integrasi, atau menjawab "bagaimana API-nya diuji" |
| [19](19-lembar-kerja-pilot.md) | Lembar kerja pilot: PO nyata, SUS, waktu |
| [20](20-audit-sistem.md) | Audit status: apa yang terbukti, apa yang tidak |
| [`docs/17-spike-leptos-wasm.md`](17-spike-leptos-wasm.md) | **Spike WASM**: `spike/leptos/` (Leptos 0.8 CSR, baca-saja), `tools/spike/leptos.sh`, lembar ukur, langkah promosi | Saat menguji kelayakan/ menjawab pertanyaan WASM |
| [`docs/16-keputusan-web-axum-ssr.md`](16-keputusan-web-axum-ssr.md) | **Keputusan**: lapisan web = Axum 0.7 SSR + JSON API, tanpa JS/WASM; Leptos ditunda beserta pemicu & rencananya | Saat menulis BAB 3/4, saat penguji bertanya "kenapa bukan Leptos" |
| [`docs/15-qa-security-checkpoint.md`](15-qa-security-checkpoint.md) | Laporan QA & security: status per task, 14 temuan + perbaikannya, bukti build/test dan uji image produksi | Sebelum merge / saat sidang ditanya keamanan |
| [`db/schema.sql`](../db/schema.sql) | DDL lengkap (users, suppliers, purchase_orders, po_items, extraction_jobs, extraction_fields, audit_entries) | Saat migrasi DB |
| [`prompts/extract_v1.md`](../prompts/extract_v1.md) | Prompt ekstraksi versi 1 (minimal) | Fase B |
| [`prompts/extract_v2.md`](../prompts/extract_v2.md) | Prompt versi 2 (few-shot + aturan tabel) — bahan eksperimen E2 | Fase B/D |
| [`db/seed.sql`](../db/seed.sql) | Data contoh: 1 admin + 2 PO contoh | Saat demo & uji UI |

## Inti Penjelasannya (versi 30 detik)

Sistem ini menerima berkas PO (PDF/scan/foto), lalu:

1. **OCR** (Tesseract) mengubah gambar menjadi teks — karena PO dari vendor sering berupa scan/foto.
2. **LLM** mengubah teks bebas itu menjadi **JSON terstruktur** (nomor PO, tanggal, vendor, item, pajak, total).
3. **Validator** memeriksa hasilnya secara aritmatika (subtotal, PPN, total) dan format (NPWP, tanggal).
   Hasil LLM **tidak pernah** langsung masuk database.
4. **Operator** melihat halaman review dengan penanda keyakinan (hijau/kuning/merah), mengoreksi bila perlu,
   lalu menyetujui. Setiap koreksi tercatat sebagai jejak audit.
5. Data final masuk ke **sistem administrasi pengadaan** (daftar PO, master supplier, dashboard).

Nilai akademiknya ada di **rantai end-to-end + validasi + human-in-the-loop + pengukuran akurasi**,
bukan pada pemanggilan API LLM itu sendiri.

## Langkah Pertama (7 hari ke depan)

1. Bawa `docs/01` & `docs/05` ke dosen pembimbing → minta persetujuan scope dan batasan.
   (Terutama batasan: 1 tabel per halaman, hanya PPN, LLM cloud, 3 peran user.)
2. Kumpulkan **30 PO** (asli dianonimkan atau PO buatan sendiri) + isi ground truth JSON-nya.
   Ini pekerjaan yang paling sering ditunda, padahal paling menentukan.
3. Pasang lingkungan Rust di laptop: `rustup`, Tesseract + `ind.traineddata`, satu API key LLM.
   Catat versi semuanya di `docs/progress.md` (dibutuhkan di BAB 4).
4. Jalankan Fase A (`docs/05` §3): workspace + `po-core` (Rupiah, tanggal, NPWP) + unit test.

## Infrastruktur & Biaya (ringkas)

| Komponen | Pilihan | Biaya |
|---|---|---|
| OCR | Tesseract (lokal) | gratis |
| LLM | API cloud, model kecil (`gpt-4o-mini` kelas) | ± Rp 50–500 per dokumen; siapkan ± Rp 100–300 ribu untuk seluruh eksperimen |
| Database | SQLite | gratis |
| Hosting demo | laptop sendiri | gratis |
| Hosting online (opsional) | VPS 1–2 GB RAM / Docker | ± Rp 50–100 ribu/bulan |

**Catatan Vercel:** aplikasi ini butuh proses server jangka panjang + Tesseract native, sehingga
Vercel (serverless) bukan tempat yang tepat untuk sistem utamanya. Jika ingin ada URL publik,
gunakan VPS/container; Vercel hanya cocok untuk halaman profil proyek statis.

## Rekomendasi Pengerjaan (jawaban atas pertanyaan Anda)

Saya sarankan **mulai dari dokumen & data, bukan dari kode UI** — dan itu sudah saya kerjakan:
dokumen penjelasan + plan lengkap ada di folder `docs/`. Urutan rekomendasi:

1. **Sekarang:** setujui `docs/01` (scope & batasan) dengan pembimbing. Ini mencegah rework besar.
2. **Minggu 1–3:** dataset + ground truth (jangan dilewati).
3. **Minggu 4–8:** Rust `po-core` → OCR → LLM → validasi, lewat CLI dulu (belum web).
   Dengan cara ini, inti penelitian terbukti jalan tanpa terganggu urusan UI.
4. **Minggu 9–10:** bangun lapisan web Axum (SSR + JSON API). Leptos/WASM **ditunda** (`docs/16`);
   ke HTMX/Askama — pipeline tidak berubah.
5. **Minggu 11–16:** eksperimen, evaluasi, tulisan.

Alasan urutan ini: risiko terbesar skripsi ini adalah **akurasi ekstraksi**, bukan tampilan web.
Buktikan akurasi lebih dulu, baru bungkus dengan sistem — sehingga di sidang Anda punya angka
sebelum ditanya soal UI.

## Status Pengerjaan Kode

| Bagian | Status | Keterangan |
|---|---|---|
| Setup workspace Rust | ✅ selesai | 3 crate: `po-core`, `po-db`, `po-app`; `rust-toolchain.toml`, `rustfmt.toml`, `.env.example` |
| `po-core` (aturan bisnis) | ✅ selesai & teruji | uang, tanggal ID, NPWP, normalisasi, validasi V1–V8, confidence, supplier match |
| Database | ✅ selesai & terverifikasi | `migrations/0001`–`0003`, `db/schema.sql` (10 tabel), repository `sqlx`, `db/app.db` terbangun & lolos pemeriksaan |
| Dataset sintetis | ✅ selesai & terverifikasi | 200 dokumen (PDF/PNG/JPG; 150 normal / 50 mendesak) + ground truth + manifest + seed SQL, deterministik |
| CLI `po-app` | ✅ selesai | `migrate`, `seed`, `seed-synthetic`, `check`, `status` |
| `po-ocr` | ✅ kode selesai (mock teruji; Tesseract butuh libtesseract) | Fase B1–B2 |
| `po-llm` | ✅ kode selesai (mock teruji; OpenAI/Gemini/Groq butuh API key) | Fase B3–B5 |
| Pipeline + CLI `extract`/`doctor` | ✅ selesai | Fase C3 |
| Biner `eval` + metrik | ✅ selesai | Fase D1 |
| Harness E0–E6b + manifest + tafsir otomatis | ✅ kode; test lulus di CI | Fase D2 — lihat `docs/10` |
| Uji ketahanan E6 + pratinjau dokumen + antrean | ✅ kode; test lulus di CI | Fase D6 — lihat `docs/10` |
| Web (Axum SSR + JSON API), auth, RBAC | ✅ kode; test lulus di CI | Fase C4–C7 — lihat `docs/09` |
| Antarmuka Leptos (WASM) | ⬜ belum | Ditunda dengan pemicu tercatat (`docs/16`); JSON API `/api/*` sudah tersedia |

Perintah cepat:

```bash
make setup && make dataset && make verify-all   # tanpa perlu Rust
cargo test --workspace                          # seluruh uji (po-core + ocr + llm + pipeline)
cargo run -p po-app -- doctor                   # kesiapan lingkungan
cargo run -p po-app -- extract <berkas> --dry-run --json
cargo run -p eval -- --provider mock            # evaluasi akurasi

# aplikasi web
cargo run -p po-app -- migrate && cargo run -p po-app -- seed-synthetic
PO_PASSWORD='Rahasia123!' cargo run -p po-app -- create-user \
    --email admin@pengadaan.local --name Administrator --role admin
cargo run -p po-app -- serve                     # http://localhost:3000
```

## Catatan Lingkungan Kerja

Sandbox tempat saya bekerja **tidak memiliki toolchain Rust dan tidak dapat mengakses crates.io**
(hanya npm/pypi/github). Karena itu, verifikasi Rust dialihkan ke **GitHub Actions**
(`.github/workflows/ci.yml`), yang menjalankan toolchain sungguhan:

- `cargo check --workspace --all-targets` — galat tampil sebagai **anotasi pada baris kode**,
- `cargo test` **per crate** — hasil tiap crate diringkas di halaman run,
- `eval run/compare/calibrate` dengan provider `mock` — melatih jalur evaluasi tanpa API key,
- `make verify-all` — bagian non-Rust (dataset, DB, pratinjau web).

Status terakhir: **ketiga job hijau, 0 anotasi**. CI ini yang menemukan 24 cacat yang tidak
mungkin terlihat lewat pemeriksaan statis (rinciannya di `docs/progress.md`). Tetap disarankan
menjalankan `cargo test --workspace` di laptop Anda sendiri sebelum sidang, karena lingkungan
runner (tanpa Tesseract/Poppler) berbeda dari lingkungan demo.

Yang **sudah** dijalankan dan diverifikasi di sandbox (tanpa Rust):

- dataset sintetis 200 dokumen + `tools/dataset/verify.py` (aritmatika, keunikan, hash),
- database SQLite `db/app.db` + `tools/db/init_sqlite.py` (subtotal, total, status, FK, integrity),
- idempotensi seed (`db/seed.sql` dijalankan dua kali tanpa duplikasi),
- paritas `db/schema.sql` dengan **seluruh** migrasi (0001 + 0002 + 0003) — 22 objek identik,
- logika lapisan web lewat mirror Python (`python3 tools/web/preview_web.py`):
  escape HTML, ambang badge keyakinan, cookie sesi, anti open-redirect, sanitasi nama
  berkas unggahan, filter daftar PO, `build_patch`, dan SHA-256.

Jika `cargo build` gagal, kirimkan pesan error-nya — perbaikan kecil pada API crate biasanya
cukup, dan struktur desainnya tidak perlu berubah.
