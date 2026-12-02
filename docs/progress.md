# Log Progres

Catat setiap sesi kerja. Berkas ini adalah bahan mentah **BAB 4 (Implementasi)** — tanggal,
keputusan, masalah, dan solusinya. Jangan dihapus.

Format singkat:

```
## YYYY-MM-DD — <judul singkat>
- Dilakukan: ...
- Keputusan: ... (alasan)
- Masalah: ... (cara mengatasi)
- Selanjutnya: ...
```

---

## 2026-12-02 — Perencanaan & dokumen awal
- Dilakukan: membaca SK judul (PDF), menyusun dokumen penjelasan judul, arsitektur,
  skema data & validasi, panduan implementasi Rust, timeline 16 minggu, rencana evaluasi,
  DDL database, dan 2 versi prompt ekstraksi.
- Keputusan:
  - Stack: Rust + Axum + Leptos (SSR), OCR Tesseract lokal, LLM cloud via trait `LlmProvider`.
  - Uang disimpan sebagai integer rupiah (`i64`), bukan `f64`.
  - Hasil LLM tidak pernah langsung masuk DB — wajib lewat validasi V1–V8 + review manusia.
- Masalah: sandbox tidak punya toolchain Rust & tidak bisa akses crates.io → kode belum
  dapat dikompilasi di sini; `cargo check` harus dijalankan di laptop.
- Selanjutnya:
  1. Setujui scope & batasan (docs/01 §6) dengan pembimbing.
  2. Kumpulkan 30 PO + ground truth.
  3. Pasang Rust + Tesseract + API key, lalu mulai Fase A (docs/05 §3).

## 2026-12-02 (lanjutan) — Setup, database, dan dataset sintetis
- Dilakukan:
  - Workspace Rust: `crates/po-core`, `crates/po-db`, `crates/po-app` + `rust-toolchain.toml`,
    `rustfmt.toml`, `.env.example`, `Makefile`, `migrations/0001_init.sql`.
  - `po-core` lengkap: `money` (Rupiah i64 + parser ID/EN), `date` (bulan Indonesia + noise OCR),
    `npwp`, `normalize` (nomor PO, nama supplier, satuan), `schema` (Raw → Normalized),
    `validate` (V1–V8), `confidence` (4 sinyal + ambang), `supplier_match` (NPWP → nama → fuzzy).
  - `po-db` dengan `sqlx`: model, repository transaksional, migrasi embedded.
  - `po-app` CLI: `migrate`, `seed`, `seed-synthetic`, `check`, `status`.
  - Generator dataset sintetis (`tools/dataset/`) — PDF (reportlab), PNG/JPEG (Pillow),
    degradasi foto HP & dokumen rusak, ground truth + manifest + seed SQL. Deterministik.
  - Verifikator dataset & database (`tools/dataset/verify.py`, `tools/db/init_sqlite.py`).
- Hasil terverifikasi di sandbox: 54 dokumen (24 digital, 14 scan, 12 foto, 4 rusak), 264 item,
  DB 56 PO/267 item, semua pemeriksaan aritmatika & integritas lulus.
- Keputusan:
  - Satuan pada ground truth memakai bentuk **kanonik** ("buah" → "pcs") karena `po-core`
    juga menormalkan; evaluasi jadi adil dan dapat dipertahankan saat sidang.
  - Seed SQL memilih supplier lewat NPWP (subquery), bukan id hardcoded, agar idempoten.
  - Uang tetap `i64` di seluruh lapisan; `REAL` hanya untuk `tax_rate` dan `qty`.
- Masalah & solusi:
  - Bug tata letak: kolom "Harga Satuan" bertabrakan dengan "Jumlah" → menyatukan angka saat OCR
    (error E-SEG palsu). Solusi: kolom dihitung sebagai persentase lebar konten.
  - Bug parser: `No. PO: PO/2026/00123` terbaca `PO/PO/2026/00123`. Solusi: prefix diambil dari
    grup huruf terakhir sebelum tahun.
  - Bug parser tanggal: `20.10.2026` gagal karena `20.10` dikira desimal. Solusi: tokenisasi
    memisah titik/koma + rangkai token 8 digit.
  - `Summary.codes` tidak bisa `Vec<&'static str>` karena butuh `Deserialize` → diubah ke `Vec<String>`.
- Selanjutnya: Fase B1–B4 (`po-ocr` dengan `MockEngine`, `po-llm` dengan `MockProvider`),
  lalu pipeline (C3) sebelum web.

## 2026-12-02 (lanjutan 2) — Fase B: OCR, LLM, pipeline, evaluasi
- Dilakukan:
  - `po-ocr`: trait `OcrEngine`, `MockOcrEngine` (sidecar `.txt`), `TesseractEngine`
    (fitur opsional, `spawn_blocking`, parser hOCR manual), modul `pdf`
    (text layer → langsung; scan → `pdftoppm` 300 dpi).
  - `po-llm`: trait `LlmProvider`; `OpenAiProvider` (juga Groq), `GeminiProvider`;
    `MockProvider` (heuristik + mode fixture dengan perusakan terkendali);
    loader template prompt (`prompts/extract_v*.md`).
  - Pipeline: OCR → LLM → normalisasi → V1–V8 → skor per field → simpan job/field/PO.
    SHA-256 diimplementasi sendiri (diuji terhadap vektor standar) untuk deteksi duplikat.
  - CLI baru: `extract` (`--dry-run`, `--json`, `--dump-text`, `--prompt`) dan `doctor`.
  - Biner `eval`: metrik per field, mikro/makro F1, keberhasilan dokumen, presisi
    auto-accept, distribusi keputusan; keluaran `report.md` + `metrics.csv` + `details.csv`.
  - `tools/eval/preview.py`: mirror Python untuk memvalidasi logika tanpa Rust.
- Hasil pratinjau (24 PDF digital, baseline heuristik): mikro F1 = 1.000.
  Ditafsirkan jujur di `docs/08` §5: PDF digital memang mudah; beban nyata ada di 30
  dokumen scan/foto yang butuh Tesseract.
- Bug yang tertangkap pratinjau (diperbaiki di Rust + Python, masing-masing + unit test):
  1. label `total` ikut mencocokkan `Subtotal` → `total_amount` berisi subtotal;
  2. `PPN 11% 249.700` → persentase terbaca sebagai nominal (11);
  3. tanggal numerik `18/09/2026` gagal (logika tukar hari/bulan salah).
- Keputusan:
  - Tesseract di balik feature `tesseract` agar `cargo test` tidak menuntut libtesseract.
  - PDF digital tidak di-OCR (keyakinan 1.0): menghindari kesalahan yang tidak perlu.
  - Provider mock punya dua mode (heuristik & fixture) supaya eksperimen kalibrasi bisa
    dijalankan tanpa biaya API.
  - `temperature = 0` dan JSON mode diwajibkan untuk semua provider.
- Selanjutnya: Fase C4–C6 (Axum + Leptos, halaman `/po/:id/review`), lalu E1–E6 di laptop.
