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

## 2026-12-02 (lanjutan 3) — Fase C: lapisan web & halaman review

- Dilakukan:
  - Crate baru **`po-auth`**: argon2id (`m=19456,t=2,p=1`), sesi server-side di tabel
    `sessions` (token 256-bit, disimpan sebagai hash SHA-256), peran Admin/Staf/Pimpinan,
    `require_write()`/`require_admin()`.
  - Migrasi **`0002_sessions.sql`** + tabel `sessions` di `db/schema.sql`; pemeriksa
    paritas skema diubah agar membandingkan `schema.sql` dengan **gabungan semua migrasi**
    (0001+0002). Hasil: 21 objek, identik.
  - Lapisan web `crates/po-app/src/web/`: router, middleware sesi, ekstraktor `CurrentUser`,
    template HTML (fungsi Rust + `esc()`), handler dasbor/daftar/detail/review/unggah/auth/
    health, JSON API untuk Leptos, `static/app.css`, `server.rs` (graceful shutdown).
  - Halaman **`/po/:id/review`**: nilai mesin (badge hijau/kuning/merah + temuan validasi)
    berdampingan dengan input koreksi; hanya perubahan nyata yang masuk `audit_entries`.
  - CLI baru: `serve` (`--bind`, default `0.0.0.0:3000`), `create-user`, `hash-password`.
  - Query DB baru untuk web (`list_pos`, `count_pos`, `dashboard_stats`,
    `update_po_from_review` dengan nilai uang ber-`i64`).
  - `tools/web/preview_web.py`: mirror Python (escape HTML, badge, cookie, anti open-redirect,
    sanitasi nama berkas, filter, `build_patch`, SHA-256) → semua lulus.
- Keputusan:
  - **SSR lebih dulu, Leptos menyusul**: halaman inti adalah formulir; SSR berfungsi tanpa
    JavaScript dan berisiko jauh lebih kecil untuk kode yang belum pernah dikompilasi.
    Leptos akan memakai JSON API yang sudah ada.
  - Tanpa mesin template: semua keluaran dinamis lewat satu fungsi `esc()` — tidak ada jalur
    yang bisa melewati escape.
  - Kata sandi akun contoh di `db/seed.sql` diganti menjadi **hash placeholder yang valid
    secara sintaks** (sebelumnya `$argon2id$...$PLACEHOLDER` yang membuat verifikasi gagal
    parsing). Akun nyata dibuat lewat `create-user`.
  - SHA-256 hanya ada **satu** implementasi (`po_auth::sha256_hex`), dipakai bersama oleh
    hashing token sesi dan deteksi duplikat berkas di pipeline.
  - Unggah **tidak** langsung mengekstraksi: unggah menyimpan berkas + lampiran, ekstraksi
    dijalankan lewat CLI/antrean. Alasan: proses panjang memblokir request HTTP dan
    menyembunyikan parameter eksperimen.
- Masalah & solusi:
  - `update_po_from_review` sempat membangun semua nilai sebagai `String` (termasuk nominal) →
    ditulis ulang: teks lewat `set_clause`, nominal lewat closure bertipe `i64`.
  - `Option<Extension<Session>>` tidak dijadikan penopang desain → diganti ekstraktor
    `CurrentUser` (implementasi `FromRequestParts` sendiri, `Infallible`) sehingga perilakunya
    eksplisit dan tidak bergantung varian API ekstraktor opsional.
  - Sanitasi nama berkas: `../../etc/passwd` semula menjadi `.._.._etc_passwd`; sekarang
    komponen jalur dibuang lebih dulu → `passwd.png` (diperbaiki di Rust dan mirror Python).
- Batas jujur yang harus ditulis di BAB 6: cookie belum `Secure` (demo HTTP), belum ada
  pembatasan laju, belum ada token CSRF eksplisit, pratinjau PDF di samping form belum ada.
- Selanjutnya (di laptop, karena sandbox tanpa `cargo`):
  1. `cargo check --workspace` → laporkan galat pertama;
  2. `cargo test --workspace` (total 207 unit test; 36 di antaranya baru untuk web & auth);
  3. jalankan `serve`, uji alur: login → daftar → review → koreksi → audit → setujui;
  4. E1–E6 (akurasi OCR/LLM di 30 dokumen scan/foto).

## 2026-12-02 (lanjutan 4) — Fase D2–D6: eksperimen, ketahanan, pratinjau, antrean

- Dilakukan:
  - **Harness eksperimen** (`eval/src/experiments.rs`): setiap percobaan menulis
    `manifest.json` (konfigurasi + kondisi lingkungan + hasil) ke
    `eval/experiments/<kode>-<label>/`, plus `report.md`.
  - **Subperintah `eval`**: `run`, `compare` (E2 prompt, E3 model, E4 OCR),
    `robustness` (E6), `experiments` (ringkasan). Perilaku lama tanpa subperintah tetap.
  - **Tafsir otomatis**: peringatan yang dihasilkan dari data (provider mock, F1 = 1.000,
    hasil identik, auto-accept salah) sehingga tabel BAB 5 tidak ditafsirkan terlalu jauh.
  - **`po-core::robustness`**: pemeriksaan awal berkas (E6) — kosong, terlalu besar, jenis
    tak dikenal, PDF terenkripsi, PDF terpotong, berkas kecil, batas halaman. Dipakai oleh
    halaman unggah, pipeline, dan biner `eval` (satu aturan, tiga pemakai).
  - **Pratinjau dokumen** di halaman review: tata letak dua kolom (dokumen kiri, form kanan),
    endpoint `/po/:id/document` dan `/document/download` (wajib login, header `nosniff`).
  - **`pdf_merge`**: perakit PDF satu halaman dari JPEG dengan tabel xref yang benar;
    `templates/blank.pdf` (741 byte) sebagai acuan struktur, divalidasi `pypdf`.
  - **Antrean unggahan**: `po-app extract-queue`, `repo::pending_uploads`; perbaikan
    lampiran ganda lewat `oldest_attachment_by_sha` + `link_job_attachment`.
  - `po-llm::provider_from_config_with_prompt` agar E2 benar-benar membandingkan template
    prompt dari folder `prompts/`, bukan prompt bawaan provider.
- Keputusan:
  - Eksperimen **wajib** punya manifest. Tanpa itu angka BAB 5 tidak dapat dilacak.
  - Jenis berkas ditentukan dari **isi** (magic bytes), bukan ekstensi — ekstensi mudah
    dipalsukan dan menghasilkan pesan galat yang menyesatkan.
  - Batas ukuran berkas hanya punya satu definisi (`po_core::robustness::MAX_FILE_BYTES`),
    diuji agar halaman unggah tidak punya angka sendiri.
  - PDF pratinjau dirakit sendiri (±120 baris) daripada menambah crate PDF: kebutuhan satu
    halaman satu gambar tidak sepadan dengan rantai dependensi baru.
  - `extract-queue` memakai fungsi ekstraksi yang sama dengan `extract` — tidak ada jalur
    kode kedua.
- Masalah & solusi:
  - `templates/blank.pdf` versi pertama menyebut `3 0 obj` di dalam komentar sehingga
    pencarian offset menemukan komentar (bukan objek) dan `pypdf` gagal membaca. Solusi:
    komentar tidak boleh memuat pola `N 0 obj`; offset dihitung dari badan objek.
  - `eval` sempat memakai `eval.rs` sebagai nama modul + biner `eval` → bentrok nama crate
    (`cargo` menolak crate bin yang mengimpor dirinya sendiri). Modul dinamai
    `experiments`.
- Batas jujur: E2/E3 tidak bermakna dengan provider `mock`; pratinjau hanya halaman pertama
  untuk berkas gambar; sorotan `bbox` belum ada (kolom tersedia, pipeline belum mengisi).
- Selanjutnya: jalankan `cargo check`/`cargo test` di laptop, lalu E1–E6 dengan dataset
  asli/anonymized dan LLM sungguhan.
