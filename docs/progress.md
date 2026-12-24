# Log Progres

Catat setiap sesi kerja. Berkas ini adalah bahan mentah **BAB 4 (Implementasi)** — tanggal,
keputusan, masalah, dan solusinya. Jangan dihapus.

> Catatan (2026-12-07): riwayat branch ditulis ulang untuk menghapus data pribadi,
> sehingga SHA commit berubah. SHA lama di catatan di bawah sudah diganti dengan
> SHA commit padanannya.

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

## 2026-12-02 (lanjutan 5) — menutup cacat alat ukur sebelum menjalankan eksperimen

Audit kesiapan D2–D6 menemukan tiga cacat yang membuat angka BAB 5 tidak dapat
dipertanggungjawabkan. Ketiganya diperbaiki **sebelum** API key dipakai.

### 0. Siklus crate `po-core ⇄ po-ocr` (akan menggagalkan `cargo check`)

`po-core/Cargo.toml` mendeklarasikan `po-ocr` hanya untuk satu konstanta (`MIN_USABLE_CHARS`),
padahal `po-ocr` sudah bergantung pada `po-core`. Itu **cyclic package dependency**: `cargo`
berhenti sebelum satu tipe pun diperiksa. Perbaikan: konstanta pindah ke
`po_core::robustness` (pemilik sebenarnya) dan di-reekspor `po_ocr::MIN_USABLE_CHARS`, jadi
pemanggil lama tidak berubah. Diperiksa ulang dengan pemindai dependensi: **tidak ada siklus**
di seluruh workspace.

### 1. Kalibrasi mengukur aturan yang tidak dipakai sistem

`eval` punya aturan keputusan sendiri ("`total_amount` ada → `AutoAccept`"), sedangkan
pipeline memakai `score_field` + `document_score` + temuan validasi. Artinya tabel kalibrasi
E6 menggambarkan aturan rekaan, bukan sistem — presisi 100% di laporan bisa benar sekaligus
menyesatkan.

- `score_document_fields` dipindah ke `po_core::confidence`; `pipeline::score_all` kini
  hanya mendelegasikan. Satu implementasi, dua pemakai.
- `eval` memakai `ValidationSummary::from_findings` + `score_document_fields` +
  `document_score`; ambang `--auto-accept`/`--reject` divalidasi (terbalik → dinormalkan).
- Dijaga oleh test: `keputusan_eval_memakai_aturan_yang_sama_dengan_pipeline`.

### 2. Penomoran eksperimen tidak cocok dengan naskah

Kode memakai E1 = baseline, E4 = preprocessing, E6 = robustness; `docs/06` memakai
E1 = kualitas OCR, E4 = pendekatan, E6 = kalibrasi. Sekarang diselaraskan:

| Kode | Isi | Perintah |
|---|---|---|
| E0 | baseline internal (tidak ada di `docs/06`) | `eval run` |
| E1 | OCR mentah vs preprocessing (CER/WER) | `compare --texts tesseract,tesseract-pre` |
| E2 | prompt v1 vs v2 | `compare --prompts v1,v2` |
| E3 | model A vs B (+ token, biaya, latensi) | `compare --models a,b` |
| E4 | sumber teks & jalur masukan (teks vs multimodal) | `compare --texts ...` / `--inputs teks,gambar` |
| E5 | validasi V1–V8 aktif vs mati | `compare --validate on,off` |
| E6 | kalibrasi ambang keyakinan | `calibrate` |
| E6b | ketahanan berkas buruk | `robustness` |

### 2b. `eval` memakai opsi induk setelah subperintah — akan ditolak clap

Semua contoh di `docs/10` menulis `cargo run -p eval -- compare --provider openai ...`.
Dengan `#[arg(global)]` yang belum dipasang, clap menolak `--provider` di posisi itu
("unexpected argument") sehingga **tidak satu pun perintah eksperimen di dokumentasi bisa
dijalankan**. Sekarang seluruh argumen induk bersifat `global` (boleh sebelum atau sesudah
subperintah), dan daftar pada `compare` dinamai `--texts`/`--inputs` agar tidak bentrok
dengan `--ocr`/`--input` global.

### 3. E1/E4 belum punya jalur nyata

`--ocr` sebelumnya hanya `let _ = ocr;`: teks selalu dari `source.txt` atau sintetis,
sehingga E1 (kualitas OCR) tidak pernah mengukur OCR.

- **`po-ocr::preprocess`** (baru, tanpa dependensi citra eksternal): dekode/encode PNG 8-bit
  (filter 0–4, RGB/RGBA/gray), regang kontras persentil 1–99, estimasi kemiringan
  (proyeksi horizontal, ±5°, langkah 0,25°), rotasi bilinear latar putih, ambang Otsu.
  Dipakai **pipeline** (`preprocess_for_ocr`, gagal → citra mentah + peringatan) dan **eval**.
- **`eval::okr`** (baru): jalur teks nyata — PDF digital `pdftotext`, pindaian
  `pdftoppm`→Tesseract, preprocessing opsional; plus CER/WER (Levenshtein karakter & kata,
  dinormalisasi, dibatasi 1.0) dan pelaporan **asal teks** per dokumen.
- **Multimodal** (`po-llm::multimodal` + `LlmProvider::extract_image`): base64 tanpa
  dependensi, validasi isi/MIME/batas 4 MB sebelum kirim, OpenAI `image_url`
  (`detail: high`), Gemini `inline_data`. Provider tanpa vision menolak eksplisit.
- **E5** kini mengukur yang diminta `docs/06`: temuan kritis dari validasi **penuh**
  dibandingkan dengan yang **lolos** ke keputusan/penyimpanan. Mematikan validasi hanya
  membuang pemakaian temuannya, bukan temuannya sendiri.

### Yang belum terbukti (harus diuji di laptop)

- `cargo check`/`cargo test` **belum dijalankan** — sandbox tanpa toolchain Rust.
  Unit test bertambah menjadi **300** (grep `#[test]`; sebelumnya 245).
- `inflate`/`unfilter` PNG di `po-ocr::preprocess` diverifikasi lewat **port Python 1:1**
  terhadap `zlib` nyata (blok dynamic Huffman cocok byte-per-byte) dan lewat vektor uji
  yang dihasilkan `zlib.compress`. Tetap harus dikompilasi: port Python tidak menangkap
  kesalahan tipe/borrow.
- Estimasi kemiringan juga diverifikasi lewat port Python: citra lurus → −0,5°,
  dimiringkan 3° → terdeteksi −3,0°.
- Siklus crate `po-core ⇄ po-ocr` dan penolakan opsi induk oleh clap diperiksa ulang secara
  statis (pemindai dependensi + pembacaan aturan clap). Keduanya tidak bisa diverifikasi
  tanpa kompilasi sungguhan.
- `po-ocr::preprocess` belum dibandingkan dengan hasil Tesseract sungguhan: targetnya
  koreksi kemiringan ±5° dan kontras rendah, bukan dokumen yang sangat rusak.
- Jalur multimodal belum pernah memanggil API sungguhan (butuh model vision + biaya).
- `eval compare --inputs` mengirim berkas **apa adanya**. Untuk dokumen PDF, berkas dikirim
  utuh tanpa rasterisasi; model vision OpenAI hanya menerima PNG/JPEG/WebP sehingga
  dokumen itu ditandai `skipped` (bukan dianggap 0). Untuk E4 yang lengkap, gunakan dataset
  gambar (`scan`/`photo`) atau rasterkan PDF lebih dulu.

### Selanjutnya

1. `cargo check --workspace` → kirim galat pertama; lalu `cargo test --workspace`.
2. `cargo run -p eval -- calibrate --provider mock --limit 5` (uji alur tanpa API key).
3. Pasang `tesseract-ocr-ind` + `poppler-utils`, jalankan `make eval-ocr`.
4. Dengan API key: `make eval-prompt`, `make eval-model`, `make eval-input`,
   `make eval-validate`, `make eval-calibrate` — satu variabel per percobaan.

## 2026-12-02 (lanjutan 6) — D4: alat SUS, waktu manual vs sistem, grafik BAB 5

- Dilakukan:
  - **`tools/eval/d4_pengguna.py`** (baru, tanpa dependensi wajib):
    - `sus` — baca CSV jawaban (q1..q10), hitung skor Brooke (item ganjil `x−1`, genap
      `5−x`, ×2,5), rata-rata, SD, CI 95%, kelas interpretasi (Bangor/Sauro), dan
      peringatan bila jumlah responden < 5.
    - `waktu` — rata-rata/median/rentang manual vs sistem, penghematan %, rata-rata field
      dikoreksi, serta **uji Wilcoxon signed-rank** berpasangan per nomor PO.
    - `grafik` — parse tabel `eval/experiments/comparison.md` (bukan hitung ulang) →
      `grafik-f1.csv` + tabel Markdown siap tempel; PNG bila matplotlib ada.
    - `contoh` — templat CSV + **kuesioner SUS Bahasa Indonesia siap cetak**.
    - `--self-test` — SUS netral = 50, SUS sempurna = 100, penolakan skala 0/6 & jumlah
      jawaban ≠ 10, Wilcoxon, dan parser tabel; ikut `make verify-all`.
  - Target `make d4-contoh|d4-sus|d4-waktu|d4-grafik|d4-test` + entri `make help`.
  - `docs/10` §3: alur kerja, rumus & rujukan, jebakan yang dicegah, batas jujur.
- Keputusan:
  - Alat D4 **tidak** masuk biner `eval`: angkanya berasal dari manusia, bukan pipeline.
    Menaruhnya di sana akan menambah permukaan build tanpa manfaat.
  - Skor SUS dihitung dengan aturan Brooke apa adanya; jawaban di luar 1–5 **ditolak**,
    bukan dijepit — nilai 0/6 hampir selalu berarti responden salah membaca skala.
  - Grafik dibuat dari `comparison.md` hasil biner Rust, supaya gambar dan tabel di naskah
    tidak mungkin berbeda.
- Masalah & solusi:
  - `--out` yang hanya didefinisikan pada induk argparse membuat contoh
    `... sus --input x --out y` gagal ("unrecognized arguments"), persis seperti masalah
    clap pada `eval`. Solusi: `--out` juga diterima di setiap subperintah (`SUPPRESS`).
  - matplotlib tidak tersedia di sandbox → PNG dilewati dengan pesan yang menyebutkan cara
    memasang dan bahwa grafik dari CSV di Excel/Sheets juga sah.
  - `Makefile`: target ber-API-key kini **gagal cepat** bila `OPENAI_API_KEY` kosong, dan
    `eval-prompt|eval-model|eval-input|eval-validate|eval-calibrate` menambahkan
    `--provider openai` eksplisit (sebelumnya akan diam-diam memakai `mock`); `eval-ocr`
    memakai `--texts` (nama lama `--ocr` sudah tidak ada); tambah `eval-mock`.
  - `docs/10` §3.5: tabel satu-variabel-satu-percobaan + alasan penolakan tanpa API key.
- Masalah & solusi (make):
  - `$(define multiline)` yang diletakkan tanpa tab di posisi resep menghasilkan
    **"missing separator"**. Solusi: definisi `define butuh_openai` dipanggil sebagai
    `\t$(butuh_openai)` (tab + ekspansi), sehingga tiap baris tetap menjadi baris resep.
- Selanjutnya: isi `eval/d4/sus.csv` & `waktu.csv` dengan responden nyata, jalankan
  `make d4-sus`/`d4-waktu`; setelah ada `comparison.md` sungguhan, `make d4-grafik`.

## 2026-12-02 (lanjutan 7) — audit sebelum `cargo check` (belum bisa dikompilasi)

Sandbox tetap tanpa Rust, jadi yang bisa dilakukan adalah audit statis. Empat cacat
ditemukan dan diperbaiki **sebelum** pengguna menjalankan `cargo test`:

1. **Uji E6 menghukum PO yang sebenarnya benar.** `cmd_calibrate` menandai dokumen "salah"
   bila ada temuan validasi kritis *apa pun*, termasuk temuan yang tidak memengaruhi nilai
   (mis. spasi berlebih pada nama supplier). Akibatnya presisi auto-accept E6 tidak bisa
   dibandingkan dengan F1 pada tabel yang sama dan ambang optimal bisa bergeser.
   Sekarang "benar" = nilai field kritis tepat terhadap ground truth; kebocoran temuan
   kritis tetap diukur di E5 (`blocking_leaked`), tempatnya memang di sana.
2. **`skipped` tidak sampai ke tabel.** `Report.skipped` sudah dihitung tetapi tidak
   disalin ke `RunResult`, sehingga tabel perbandingan menampilkan "Dokumen 24" walau 4
   dokumen dilewati. Sekarang ada field `RunResult::skipped` + kolom **Dilewati** yang
   hanya muncul bila memang ada yang dilewati (kosong → "—", bukan "0"), plus test
   `kolom_dilewati_hanya_muncul_saat_ada_yang_dilewati`.
3. **Salah eja `--texts` tampak seperti masalah dataset.** Nilai tak dikenal baru terlihat
   sebagai "semua dokumen dilewati" (gejala sama dengan Tesseract tak terpasang).
   Ditambah `cek_mode_teks()` yang menolak di awal + test `mode_teks_tak_dikenal_ditolak_di_awal`.
4. **`cargo test -p po-llm` sendirian akan gagal:** `#[tokio::test]` di `mock.rs` butuh
   fitur `macros`, yang hanya datang dari crate lain di workspace. Ditambah
   `[dev-dependencies] tokio = { features = ["macros","rt"] }`.

Perbaikan lain:

- `RunResult` di helper test memakai `..Default::default()` agar field baru tidak memaksa
  menyunting setiap literal.
- `interpret()` menambah tafsir bila ada dokumen terlewat (F1 dengan penyebut berbeda tidak
  boleh dibandingkan), dan test memastikan jumlah sel tiap baris tabel sama dengan header —
  kolom baru mudah membuat sel bergeser, dan tabel bergeser tetap "terlihat sah".
- Parser `comparison.md` pada alat grafik kini **menolak** baris yang selnya tidak sejajar
  (dulu dilewati diam-diam, sehingga grafik bisa dibuat dari sebagian baris).
- `docs/06` §5 menyebut alat D4 yang sudah tersedia; §2 menambahkan catatan bahwa grafik
  dibuat dari laporan Rust, bukan dihitung ulang.
- `eval experiments` (ringkasan manifest) tidak lagi mencetak **F1 0.000** untuk manifest
  E6/kalibrasi (angkanya per ambang, ada di `report.md`) dan untuk percobaan `skipped`;
  keduanya kini bertanda `—`/`dilewati`, plus kolom jumlah dokumen.
- `eval/d4/` masuk `.gitignore`: berisi jawaban responden nyata, tidak boleh masuk riwayat git.
- `eval experiments` kini juga **menulis** `eval/experiments/summary.md` (tabel + kolom
  dokumen + kumpulan peringatan unik antar-manifest) dan gagal jelas bila tidak ada
  manifest terbaca — sebelumnya tabel hanya tercetak ke layar dan hilang saat terminal
  ditutup, padahal itu bahan "batasan penelitian" di BAB 5.

Jumlah test sekarang **303** (`#[test]` 284 + `#[tokio::test]` 19; sebelumnya 300).

Manifest lama tetap terbaca: `RunResult.skipped` dan `Manifest.warnings` diberi
`#[serde(default)]`, dengan test `manifest_lama_tanpa_field_baru_tetap_terbaca` — tanpa ini,
riwayat percobaan yang sudah ada akan dianggap "manifest tidak terbaca".

**Masih belum dikompilasi.** Urutan yang disarankan saat ada toolchain:
`cargo check --workspace` → `cargo test --workspace` → `cargo test -p po-llm` (memastikan
dev-dependencies cukup) → `cargo run -p eval -- run --provider mock` →
`compare --texts synthetic` → `calibrate --provider mock --limit 5`.

## 2026-12-03 — CI sungguhan: workspace terkompilasi & seluruh test lulus

Selama ini semua kode hanya diverifikasi statis karena sandbox tidak punya Rust. Sekarang
ada `.github/workflows/ci.yml` (`rust-ci`) yang menjalankan toolchain sungguhan di GitHub
Actions, dan **hasilnya hijau**:

```
build + test            success   (cargo check --all-targets, test per crate,
                                   eval run/compare/calibrate dengan provider mock)
fmt + clippy (penasihat) success
make verify-all         success   (bagian non-Rust: dataset, DB, pratinjau web)
anotasi                 0         (tidak ada galat maupun peringatan action)
```

### Yang ditemukan CI (24 cacat nyata, tidak satu pun terlihat secara statis)

**Galat kompilasi (10 baris tabel)** — semuanya akan menggagalkan `cargo build`:

| Lokasi | Masalah |
|---|---|
| `po-core/schema.rs` | `parse_date` (NaiveDate) di-`or_else` dengan `parse_date_iso` (String) |
| `po-core/normalize.rs` | `normalize_po_number` mengembalikan `String`, bukan `Option<String>`; `UNIT_ALIASES` dideklarasikan 30 padahal berisi 32; peminjaman buffer sementara `PATHEXT` |
| `po-core/lib.rs` | `NormalizedItem` tidak diekspor padahal dipakai `po-db` |
| `po-ocr/pdf.rs` | `Option<i32>` di `#[error(...)]` (tidak ber-`Display`) |
| `po-ocr/lib.rs` | test `panic!(\"{other:?}\")` pada `Box<dyn OcrEngine>` (tidak `Debug`) |
| `po-db/repo.rs` | `.await` di dalam closure |
| `po-llm/mock.rs` | `Perturbation` menurunkan `Eq` padahal berisi `f64` |
| `po-auth/lib.rs` | `?` pada `sqlx::Error` tidak bisa menjadi `AuthError` (perlu `From`) |
| `po-app/build.rs` | pemeriksa skema memecah SQL pada `;` sebelum membuang komentar |
| `po-app/po_detail.rs` | `String::push_str` diberi `String` (butuh `&str`) |
| `eval/okr.rs`, `eval/main.rs` | `.await` di fungsi non-async, `Result` tanpa parameter tipe, `Result` vs future, `Option<RunConfig>` di-`unwrap_or_default()`, perpindahan nilai `cli` oleh `..cli` |

**Perilaku salah yang tertangkap test (13):**

1. `normalize_po_number` tidak memecah grup pada spasi → `INV 2026 0012` tidak pernah
   dinormalisasi menjadi `INV/2026/0012`.
2. `parse_qty("-1")` menjadi `1` (tanda minus dibuang penyaring digit), sehingga validasi
   "qty tidak boleh negatif" di halaman review **tidak pernah tercapai**.
3. V6 memakai `rate + 0.01` untuk konvensi DPP nilai lain → 13% saat tarif 12%
   (seharusnya 11% dari harga jual, PMK 131/2024).
4. `split_qty_unit("Kabel NYM 100 meter")` tidak menghasilkan qty (angka tidak di awal).
5. Kemiripan nama supplier hanya Levenshtein: "Sinar Abadi" vs "Sinar Abadi Teknik" = 0,61
   → tidak muncul sebagai saran. Ditambah kemiripan token (Dice).
6. Persentil regang kontras memakai `>=` → citra seragam berubah menjadi 255.
7. Tiga test memakai contoh teks < 40 karakter untuk menguji "teks cukup panjang".
8. Dua test memakai jalur relatif (`prompts/`, `templates/blank.pdf`) padahal CWD cargo
   test adalah root crate, bukan root workspace.
9. Test E6 menghukum PO yang nilainya benar hanya karena ada temuan non-kritis.
10. Ekspektasi test yang salah hitung: rata-rata keyakinan 0,86 (seharusnya 0,84), skor
    "aturan gagal" 0,86 (maksimum 0,70), NPWP 16 digit dianggap tidak sah.
11. `UnitAliases`/`normalize.rs` juga kehilangan `unit_alias` helper → ditambahkan.

### Perubahan pada CI itu sendiri

- `cargo check --message-format=json | tools/ci/annotate_errors.py` → galat tampil sebagai
  **anotasi pada baris kode** (log mentah job GitHub tidak selalu dapat diunduh).
- Test dijalankan **per crate** dengan status diambil dari `cargo` (bukan status pipa), lalu
  diringkas per crate di job summary.
- `--color never` + pembuangan ANSI di parser: kode warna membuat `error[E0308]` tidak cocok
  dengan pola grep sehingga kegagalan sempat tak terlihat.
- Dataset sintetis dibangun sebelum `eval run` (data tidak di-commit).
- Action dimutakhirkan ke `checkout@v5`, `setup-python@v6`, `upload-artifact@v6` (v5 masih
  menargetkan Node 20 dan memunculkan peringatan pada setiap run).
- `fmt + clippy` tidak lagi memakai `continue-on-error: true`. Penanda itu tetap menempelkan
  anotasi `Process completed with exit code 1` pada file `.github` dengan nomor baris sintetis
  (3097) — job hijau tapi tampak merah saat anotasi diperiksa. Sekarang hasil fmt/clippy
  diringkas di job summary dan langkahnya keluar 0 (tetap penasihat, bukan penghalang).
- `tools/ci/annotate_errors.py --self-test` ikut `make verify-all`.

Check terakhir (`824e126` + perbaikan job lint): **ketiga job success, 0 anotasi**.

Jumlah atribut test sekarang **312** (290 `#[test]` + 22 `#[tokio::test]`, sudah termasuk
4 di `build.rs` dan 3 uji integrasi web di `crates/po-app/tests/e2e_web.rs`).
Angka ini belum termasuk doctest.

**Sisa yang masih perlu dikerjakan pengguna:** percobaan E2–E5 dengan API key sungguhan
(`make eval-prompt`, `eval-model`, `eval-input`, `eval-validate`) dan pengisian data D4
(`eval/d4/sus.csv`, `waktu.csv`).

### Menjalankan ulang di checkout bersih — dua jalur yang ternyata rapuh

Setelah CI hijau, `make verify-all` dicoba lagi dari kondisi seperti checkout baru (dataset dan
DB dihapus). Dua langkah gagal, dan keduanya bukan soal isi kode melainkan soal **prasyarat
yang tidak dinyatakan**:

1. `make dataset` berhenti dengan "Dataset sudah ada (1 dokumen)" karena folder
   `data/synthetic/documents/` masih ada tetapi kosong (sisa reset workspace + build yang
   terhenti). Akibatnya `manifest.json` tidak pernah dibuat dan `dataset-verify` galat.
   **Perbaikan:** dataset dianggap ada hanya bila manifest **dan** dokumen ada; folder sisa
   dibangun ulang otomatis (`tools/dataset/build.py`).
2. `python3 tools/db/init_sqlite.py --verify-only` pada `db/app.db` yang belum dibangun
   berakhir dengan traceback `sqlite3.OperationalError: no such table: users`. Pesan itu
   menyesatkan: seolah skema salah, padahal DB-nya belum ada. **Perbaikan:** periksa
   keberadaan/ukuran file lebih dulu dan beri pesan `jalankan: python3 tools/db/init_sqlite.py`;
   `make db-verify` kini membangun DB sekali bila belum ada.

Keduanya jalur yang juga dipakai CI job `make verify-all (tanpa Rust)`, jadi perbaikan ini
membuat job tersebut tidak lagi bergantung pada urutan langkah manual. Setelah perbaikan:
`make dataset` → 54 dokumen, `make verify-all` → **semua verifikasi lulus** (54 dokumen lolos
V1–V8, 21 objek skema identik, 56 PO konsisten, pratinjau web & self-test lulus).

## 2026-12-03 (lanjutan) — lapisan web akhirnya benar-benar dijalankan

CI sebelumnya hanya membuktikan **kompilasi**. Lapisan web (login, unggah, review, approve)
belum pernah dijalankan satu kali pun — padahal rantai itulah inti penelitian
(*human-in-the-loop*). Sekarang ada tiga lapis pengujian, dan masing-masing menemukan
cacat yang tidak terlihat oleh lapis sebelumnya.

### Tiga lapis pengujian

| Lapis | Alat | Membuktikan |
|---|---|---|
| Unit & integrasi modul | `cargo test` per crate | logika tiap modul |
| Integrasi web tanpa port | `crates/po-app/tests/e2e_web.rs` (`tower` oneshot) | rantai login → unggah → ekstraksi → review → setujui lewat router yang sama |
| Server sungguhan | `tools/e2e/smoke.sh` (`make e2e`, job CI `web-e2e`) | server menyala, cookie lintas proses, multipart, antrean, approve, JSON API |

`po-app` dipecah menjadi pustaka + biner agar router bisa diuji tanpa membuka port.
Menjalankan server di dalam `cargo test` akan membuat uji saling menunggu port.

### Cacat nyata yang ditemukan lapis ini

1. **Halaman review terbuka untuk pengunjung anonim** — `GET /po/:id/review` menjawab
   `200` berisi nominal PO dan tombol keputusan (tombolnya baru ditolak saat dikirim).
   Penyebab: handler hanya memakai sesi untuk memilih mode baca-saja, tanpa mewajibkan
   login. Ditemukan uji “semua halaman internal menolak anonim”, bukan oleh tinjauan kode.
   Jalur lain yang ternyata juga terbuka: `/po/:id` (detail), dasbor `/`, dan tiga endpoint
   JSON API (`/api/pos`, `/api/pos/:id`, `/api/stats`). Semuanya kini menolak anonim;
   API menjawab `401` JSON, halaman dialihkan ke `/login`.
2. **Uji e2e sendiri punya dua bug** (keduanya lolos di sandbox karena tidak ada Rust,
   dan tertangkap CI): `&llm` pada `Box<dyn LlmProvider>` tidak memenuhi trait bound
   (perlu `&*llm`), dan semua uji berbagi satu folder database sehingga uji yang selesai
   menghapus folder milik uji lain → `attempt to write a readonly database` (SQLITE_READONLY_DBMOVED).
3. **`diagnose_hash` perlu tiga percobaan** sebelum benar: `ParamsString` tidak punya
   `m_cost()`, `Params` tidak punya `TryFrom<&ParamsString>`. Solusi yang benar tidak
   menyentuh tipe parameter sama sekali: verifikasi dengan sandi uji; hash sah selalu
   menjawab `Error::Password`, galat lain berarti hash tidak dapat diproses.

### Prasyarat yang ternyata tidak dinyatakan

Jalur PDF memakai Poppler (`pdftotext`, `pdfinfo`, `pdftoppm`). CI job Rust tidak
memasangnya, sehingga uji e2e gagal di tengah alur dengan pesan pemasangan Poppler —
bukan karena kode salah. Poppler kini dipasang kedua job Rust; Tesseract tetap tidak
dipasang karena OCR di uji memakai mock.

### Hasil

```
build + test            success   (0 anotasi)
fmt + clippy            success   (0 anotasi)
e2e web (server + curl) success   (0 anotasi)
make verify-all         success   (0 anotasi)
```

Uji e2e menambahkan 3 test integrasi (alur lengkap, RBAC pimpinan, unggahan berbahaya)
dan 17 pemeriksaan di `smoke.sh`. Angka ini yang bisa dikutip di BAB 4 sebagai bukti
sistem berjalan, bukan hanya terkompilasi.

## 2026-12-03 (lanjutan 2) — bahan BAB 4–5 yang bisa dilacak

Angka di skripsi harus bisa dibuka kembali oleh penguji. Sebelum ini, tabel BAB 5 harus
disalin manual dari beberapa berkas (`eval/report.md`, `metrics.csv`, setiap
`experiments/*/manifest.json`) — lambat dan rawan salah kutip.

Sekarang `make bab5` membangkitkan tiga berkas dari keluaran nyata:

| Berkas | Isi |
|---|---|
| `docs/bab5/bab5-bahan.md` | tabel metrik per field, rekap percobaan, definisi TP/FP/FN, kondisi lingkungan, keterbatasan |
| `docs/bab5/metrics.csv` | gabungan metrik seluruh percobaan (siap diolah Excel/R) |
| `docs/bab5/lampiran-gambar.md` | 13 gambar yang harus diambil, lengkap dengan nama berkas dan cara memperolehnya |

Aturan yang dijaga alat ini:

1. **Mikro F1 dihitung ulang dari tabel**, bukan dibaca dari ringkasan manifest. Bila
   keduanya berbeda, tabel yang benar.
2. **Pratinjau Python punya ruang sendiri** dan ditandai *BUKAN hasil resmi*. Tanpa
   pemisahan ini, angka mirror mudah terlanjur dikutip sebagai hasil biner `eval`.
3. **Peringatan manifest dibawa apa adanya** (provider mock, Tesseract tidak tersedia)
   ke bagian keterbatasan — batasan tampil di samping angka, bukan di catatan pribadi.
4. **Jalur relatif**, bukan absolut, agar dokumen bisa dipakai di mesin lain.

`docs/11-bahan-bab4-bab5.md` memetakan subbab per subbab: apa isinya, dari berkas mana
angkanya, dan jawaban singkat untuk enam pertanyaan yang paling sering muncul saat sidang.

`tools/bab5/susun.py --self-test` (12 pemeriksaan: parser CSV rusak, urutan field,
mikro F1, manifest kosong, manifest lengkap, CSV gabungan) ikut `make verify-all`, dan CI
membangkitkan bahan sebagai uji asap + artefak `bahan-bab5`.

**Batas jujur:** karena sandbox tidak punya Rust, dokumen saat ini memuat **pratinjau
Python** (baseline heuristik, 24 PDF digital, mikro F1 1,000). Angka resmi muncul setelah
`make eval-mock` dijalankan di mesin ber-Rust, lalu `make bab5` ulang — tanpa mengubah
dokumen ini secara manual.

## 2026-12-04 — Tangkapan layar BAB 4 dari CI, dan bug yang terungkap karenanya

- **Dilakukan**: job CI `tangkapan-layar` (Playwright + Chromium) memfoto lima halaman,
  menyimpannya sebagai artefak, dan — hanya bila diminta lewat
  `simpan_gambar=true` — meng-commit PNG ke `docs/bab5/gambar/bab4/`. Gambar lama
  dihapus karena isinya memperlihatkan keadaan yang salah.
- **Masalah (temuan utama sesi ini)**: gambar pertama memperlihatkan halaman review
  dengan seluruh field bertanda *tidak ada nilai mesin* dan panel *Belum ada berkas
  sumber*. Bukan masalah tampilan: `run_job` hanya menyimpan PO bila hasilnya lolos
  auto-accept. Padahal hasil yang **perlu ditinjau adalah kasus normal**, sehingga
  job berstatus `needs_review` tidak punya PO sama sekali — tombol "Setujui" tidak
  pernah bisa dipakai, dan human-in-the-loop kosong untuk tepat kasus yang paling
  sering terjadi.
- **Keputusan**: PO disimpan pada kedua kemungkinan, dengan status mengikuti analisis
  (`auto_accepted` / `needs_review`). Aturan yang tidak berubah: tidak ada jalur ke
  `approved` selain tindakan manusia. Uji e2e diubah dari "kalau ada PO / kalau tidak"
  menjadi satu jalur wajib, plus invarian *tepat satu PO approved*.
- **Masalah (rantai kedua)**: setelah perbaikan, sesi tetap berakhir. Anotasi CI
  menunjukkan `GET /po` mengalihkan. Sebabnya setiap halaman memasang form logout
  dengan tombol `type="submit"` di header, dan tombol itu lebih dulu di DOM;
  selector `button[type=submit]` yang polos menekan "Keluar", bukan "Masuk".
  Diperbaiki dengan membatasi selector ke `form[action=...]`.
- **Masalah (rantai ketiga)**: dataset tidak pernah dibangun di job itu, sehingga
  `data/synthetic/documents/PO-0001/source.pdf` tidak ada dan unggah dilewati.
  Ditambahkan langkah `tools/dataset/build.py` sebelum memotret.
- **Cara menemukan**: log job tidak dapat diunduh dari luar sandbox, jadi skrip
  dilengkapi pelaporan `::notice`/`::warning` (anotasi check-run). Tiga percobaan
  berturut-turut akhirnya terbaca dari anotasi, bukan dari gambar.
- **Selanjutnya**:
  1. Jalankan `make eval-mock` di mesin ber-Rust → `make bab5` ulang (angka resmi).
  2. Ambil g4-8 (terminal) manual; g4-1/g4-2 digambar dengan draw.io.
  3. Bila ingin g4-6 dengan panel dokumen terisi, ambil manual lewat `make demo`
     (Chromium CI tidak punya penampil PDF).

## 2026-12-04 (lanjutan) — Diagnosis: "Pemasok: belum dikenali"

- **Gejala**: tangkapan layar g4-7 menampilkan `Pemasok: belum dikenali`, padahal dokumen
  sumber memuat `CV Mitra Listrik Nusantara` dan supplier itu ada di `db/seed.sql` dengan
  NPWP yang sama.
- **Loop**: sandbox tidak punya `cargo` dan `crates.io`/`static.rust-lang.org` tidak
  terjangkau, jadi tidak ada loop lokal. Loop dibangun di CI: uji integrasi baru
  `crates/po-app/tests/supplier_link.rs` menjalankan `run_job` pada PDF yang memuat nama
  vendor, lalu menuntut `supplier_id` terisi. Ditambah job `build-test` kini mencetak nama
  tiap uji yang lulus sebagai anotasi, karena log job tidak dapat diunduh dari sini.
- **Hipotesis yang terbukti**: pipeline memanggil `analysis_to_new_po(&analysis, None, None)`
  dan `po_core::supplier_match` tidak pernah dipanggil di jalur mana pun — fitur yang sudah
  ditulis dan diuji, tetapi tidak tersambung.
- **Perbaikan**: pencocokan supplier dijalankan sebelum menyimpan; hanya kecocokan kuat
  (`Exact`) yang mengisi kolom, `Suggested` hanya dicatat di log.
- **Temuan kedua (dari merahnya loop)**: `purchase_orders` hanya punya `supplier_id`, jadi
  vendor yang tidak dikenali hilang sama sekali. Nama yang terbaca dari dokumen kini
  disimpan di catatan (`Pemasok terbaca: …`) dan ditampilkan halaman detail. Halaman pun
  membedakan "tidak ada di dokumen" dari "ada tetapi belum dicocokkan".
- **Kegagalan yang menyamar**: uji baru gagal karena PDF uji menulis `\\n` harfiah sehingga
  seluruh dokumen menjadi satu baris; dan langkah CI "Simpan ke repo" melewati penyimpanan
  selama folder sudah berisi gambar — CI hijau, gambar di repo tetap versi lama. Keduanya
  kini diperbaiki dan dicatat sebagai contoh "kegagalan yang tidak tampak salah".
- **Bukti akhir**: `web-audit.png` hasil CI menampilkan `Pemasok: CV Mitra Listrik Nusantara`;
  5 job hijau pada `71c7b42`.

## Dataset 200 dokumen + prioritas mendesak + E6b (2026-12-05)

Dataset naik dari 54 ke **200 dokumen** (88 digital, 52 scan, 44 foto, 16 rusak;
150 normal, 50 mendesak). Fitur prioritas (`priority` + `priority_source`, migrasi 0003)
menyusul di kode, web, CLI, dan JSON API.

Angka resmi E0 pada dataset baru (`eval/report.md`, dari CI): mikro F1 1.000,
200/200 dokumen tepat, presisi auto-accept 100%, skor dokumen 0.866–0.870,
E7 recall 100% (50/50). Angka ini **batas atas** jalur LLM: provider mock membaca teks
sintetis, dan tidak ada OCR sungguhan di runner.

Temuan metodologis yang harus masuk BAB 5: pada skor 0,866–0,870, sapuan ambang E6
(0,70–0,85) menghasilkan baris **identik** — ambangnya di bawah skor terendah, jadi tidak
membelah data. Laporan sekarang memperingatkan itu otomatis, dan **E6b** (`--fixture`,
drop 10% / flip 10%) menjawabnya: skor menyebar 0,737–0,870 (51 nilai), ambang terbaik
0,85 → 96/200 auto-accept dengan presisi hanya **52,1%**.

Tiga bug alat ukur yang ditemukan saat itu: `calibrate` mengabaikan `--fixture`; mode
fixture mencari folder dokumen lewat teks OCR sehingga semua dokumen gagal ("0 dokumen");
dan `susun.py` tidak membaca `out/fixture/experiments` sehingga E6b tak pernah sampai ke
`docs/bab5`.

## 2026-12-05 — QA & Security Checkpoint (tanpa fitur baru)
- Dilakukan: audit 5 aspek (alur fungsional, edge case, keamanan, responsif, regresi) atas
  seluruh riwayat task; 9 temuan diperbaiki dan diuji. Laporan: `docs/15-qa-security-checkpoint.md`.
- Keputusan:
  - Masalah utama bukan XSS/SQL injection (keduanya sudah tertutup), melainkan **masukan
    batas** dan **jawaban yang salah bentuk** — keduanya membuat permintaan sah berakhir 500
    atau pesan galat tidak dapat ditindaklanjuti.
  - Pelanggaran aturan data dijawab **409**, bukan 500: pengguna perlu tahu bahwa yang salah
    adalah nilainya, bukan servernya.
  - `login?err=` hanya menerima kode dari daftar tetap; halaman login adalah target phishing
    paling wajar karena di situlah kata sandi diketik.
- Masalah (dan cara mengatasi):
  - TAB lolos `is_safe_next` → *open redirect*. Diperbaiki dengan menolak **seluruh** karakter
    kontrol, bukan menambah satu per satu.
  - Batas badan Axum (2 MB) lebih kecil dari aturan aplikasi (20 MB) — selama ini tidak
    terlihat karena berkas uji selalu kecil. Batas kini diturunkan dari konstanta yang sama.
  - Tiga uji CI pertama gagal; dua karena perilaku aplikasi yang memang belum benar
    (pembatas diperiksa setelah sandi, `JsonRejection` ber-`text/plain`), satu karena
    assertion yang menuntut kalimat berbeda dari yang dipakai parser.
  - Log job CI tidak dapat diunduh dari sandbox ini (host penyimpanan log tidak terjangkau),
    sehingga diagnosis memakai anotasi check-run + pembacaan kode. Ini alasan `ci.yml`
    sengaja menganotasikan setiap uji yang lulus.
- Selanjutnya: lanjutkan task fitur berikutnya; jalankan `tools/demo/tangkapan_layar.py`
  dengan viewport ponsel bila verifikasi visual mobile diinginkan.

## 2026-12-05 (lanjutan) — Gambar ponsel & temuan dari gambar itu
- Dilakukan: `tools/demo/tangkapan_layar.py` memotret dua halaman pada viewport 390×844
  (`is_mobile`, cookie diwarisi lewat `storage_state`), **mengukur** `scrollWidth` sebelum
  memotret, dan melaporkan pelebaran sebagai anotasi CI. `COOKIE_SECURE` didokumentasikan
  di `.env.example` + `docs/14-deploy.md`.
- Keputusan: pengukuran (`cek_lebar`) dipisah dari peramban agar dapat diuji di self-test —
  kalau tidak, "responsif" hanya bisa dipercaya, bukan diperiksa. Ambang pelebaran dibuat
  **tanpa kelonggaran**: 1 px pun berarti ada yang tidak muat.
- Masalah: gambar ponsel pertama memperlihatkan formulir item dengan **tiga input tanpa
  label** — `.ihead` hilang di layar kecil dan `aria-label` tidak menolong pengguna mata.
  Diperbaiki dengan label terlihat yang hanya muncul di bawah 820 px, ditambah uji e2e.
  Angka dari CI: halaman 390 px, tabel dasbor 684 px bergulir sendiri.
- Lain-lain: `data/synthetic` tidak ikut di-commit, jadi `make verify-all` di sandbox baru
  perlu `python3 tools/dataset/build.py` lebih dulu (dependensi di `tools/requirements.txt`).
- Selanjutnya: `Dockerfile` + `docker-compose.yml` (lihat `docs/14-deploy.md` §7).

## 2026-12-07 — Image produksi Docker + compose + Caddyfile
- Dilakukan: `Dockerfile` multi-stage (runtime: Poppler + Tesseract `ind`+`eng`, uid 10001,
  volume `/data`, healthcheck `/healthz`), `docker-compose.yml` (`app` + `worker` loop
  `extract-queue` 60 dtk, port hanya loopback, `COOKIE_SECURE` bawaan 1), `deploy/Caddyfile`,
  `.dockerignore`, `tools/ci/cek_docker.py` (78 aturan statis + self-test 19 mutasi), dan
  workflow `docker-image` (build + 19 uji asap lewat compose). Semua hijau.
- Keputusan: `db/seed.sql` tidak ikut ke image — akun contoh tidak boleh ada di server
  publik, dan uji asap membuktikan perintah `seed` ditolak. Build memakai `--locked` dengan
  `Cargo.lock` yang dibuat CI (318 paket), karena sandbox tidak punya `cargo`.
- Masalah yang ditemukan dengan menjalankan image, bukan dengan membaca kode:
  (1) tiga aset runtime relatif direktori kerja → CSS 404 dan halaman tanpa gaya, tanpa
  galat, health check tetap hijau; diperbaiki dengan `STATIC_DIR` + peringatan saat start;
  (2) `command` worker menjadi argumen `ENTRYPOINT` → worker restart terus, antrean tidak
  pernah diproses; (3) `po-app doctor` menolak di container karena `rustc` tidak ada.
- Lain-lain: GitHub membuang anotasi `notice` beyond 10 per langkah tanpa peringatan — job
  `build + test` kini mengirim satu anotasi per crate, dan uji asap satu ringkasan.
  Heredoc berindentasi di dalam blok YAML menelan sisa skrip; hindari di workflow.
- Selanjutnya: uji *restore* dari cadangan volume; pembatas login lintas replika (Redis)
  bila `app` dijalankan lebih dari satu.

## 2026-12-07 — Data pribadi dihapus (riwayat ditulis ulang), sqlx 0.9, badge README
- Dilakukan: (1) identitas mahasiswa dihapus dari `Cargo.toml`, `README.md`,
  `docs/01-analisis-judul.md`, dan `tools/dataset/render_po.py`; dataset sintetis dibangun
  ulang dan `db/app.db` lokal diperbarui. (2) Riwayat branch ditulis ulang dengan
  `git filter-repo` lalu di-*force-push*. (3) `sqlx` 0.8.6 → 0.9.1 (`libsqlite3-sys`
  0.30.1 → 0.40.0, SQLite 3.46.0 → 3.54.1) untuk menutup RUSTSEC-2026-0459 /
  CVE-2026-119375. (4) Badge Shields.io (Opsi B) dipasang di README.
- Keputusan: placeholder `_(diisi sendiri)_` di tabel "Data SK" daripada nama contoh,
  supaya tidak ada identitas yang tampak resmi. Pembeli sintetis ketiga diganti nama
  fiktif; field itu tidak dinilai eval, jadi angka BAB 5 tidak berubah.
- Masalah: percobaan pertama menulis ulang seluruh repo dan membuat `main` berubah SHA,
  karena `filter-repo` membuang tanda tangan GPG commit akar `5b6e566` — branch pun tidak
  lagi merupakan turunan `main`. Diperbaiki dengan menulis ulang hanya rentang
  `5b6e566..<tip>` (mode `--refs`, akar menjadi commit luar yang dipertahankan).
  sqlx 0.9 hanya menerima `impl SqlSafeStr`; enam pemanggilan SQL dinamis dibungkus
  `AssertSqlSafe` setelah diaudit. `cargo install --locked sqlx-cli` tidak lagi berlaku
  karena sqlx 0.9 tidak menyertakan `Cargo.lock`.
- Bukti: `rust-ci` 367 uji lulus di 7 crate; `docker-image` build `--locked` + 19 uji asap
  lulus (image 289 MB). Run `pull_request` untuk commit yang dibuat bot `ci-lock`
  berstatus `action_required` (tidak berjalan); commit berikutnya memicu run baru.
- Lain-lain: commit lama masih dapat dibuka lewat tautan SHA langsung sampai GitHub
  memungut sampah, dan clone/fork lama tetap menyimpan data itu (lihat `docs/15` §11).
- Selanjutnya: uji *restore* dari cadangan volume; pembatas login lintas replika.

## 2026-12-07 — Keputusan lapisan web dicatat, dokumen diselaraskan

- Keputusan pembimbing/mahasiswa: **Web = Axum 0.7 (SSR HTML + JSON API `/api/*`)**;
  **Leptos/WASM ditunda ke tahap berikutnya**. Ditulis sebagai `docs/16-keputusan-web-axum-ssr.md`
  (status, alasan, alternatif yang ditolak, pagar, pemicu peninjauan, rencana spike).
- Yang diselaraskan agar tidak ada klaim ganda:
  - `docs/02` — diagram (browser menerima HTML, bukan WASM), tabel keputusan teknis,
    pohon crate (menghapus `web/` dan `po-ingest` yang tidak ada), tabel halaman §5 kini
    berkolom **status** (`✅ ada` / `⬜ rencana`).
  - `docs/04` §5 — kode `leptos_routes`/komponen sigmoid diganti bentuk yang benar-benar
    dipakai (`router_dengan_static`, `upload_submit`, `field_row`), plus §5.1 batas yang disengaja.
  - `README.md` — prasyarat tidak lagi menyuruh `rustup target add wasm32-...` atau
    `cargo install cargo-leptos trunk`; tabel teknologi menautkan `docs/16`.
  - `docs/01`, `docs/05`, `docs/07`, `docs/08`, `docs/09`, `docs/README.md` — satu baris
    rujukan, bukan lagi menyebut Leptos sebagai bagian yang sudah dibangun.
  - Komentar modul `crates/po-app/src/web/mod.rs` menyebut Leptos sebagai **ditunda**.
- Bukti: `make verify-all` lulus; tidak ada perubahan perilaku (hanya dokumentasi + komentar).

## 2026-12-07 — Utang review: N+1 daftar PO, duplikasi health, uji wiring rute

- **N+1 dihapus** (`crates/po-db/src/repo.rs`): `list_recent` dan `list_pos` dulu menanyakan
  nama supplier **per baris** (halaman 20 PO = 21 query). Sekarang satu peta
  `id → name` (`peta_nama_supplier`) dipakai bersama, jadi 2 query per halaman.
  Tidak ada SQL dinamis baru. Regresi dijaga dua uji: satu murni (`nama_supplier`),
  satu berbasis database (`daftar_po_memetakan_nama_supplier_untuk_setiap_baris`,
  termasuk PO tanpa supplier → `None`).
- **Satu sumber status layanan** (`handlers::status_layanan`): `/healthz` dan `/api/health`
  dulu menyalin blok JSON yang sama; kini keduanya memanggil fungsi yang sama sehingga
  tidak bisa menyimpang.
- **Uji kontrak rute** (`crates/po-app/tests/e2e_web.rs`, `kontrak_rute_terjaga_saat_belum_login`):
  halaman tanpa sesi → 303 ke `/login`; `/api/pos` tanpa sesi → **JSON 401** (bukan HTML);
  POST keputusan tanpa sesi tidak pernah 5xx; rute tak dikenal → 404 **HTML**; isi
  `/healthz` identik dengan `/api/health`.

## 2026-12-07 — Spike Leptos/WASM dibuat (di luar aplikasi)

- Atas permintaan: bukan hanya "ditunda", tetapi **dikerjakan sebagai spike terukur**.
  `spike/leptos/` — Leptos 0.6 (CSR) + `gloo-net`, pratinjau **baca-saja** daftar PO di atas
  `/api/pos` yang sudah ada (`App`, `Tabel`, `ambil_daftar`, `rupiah(i64)`, 2 uji unit),
  kerangka Trunk + `[[proxy]]` ke :3000, gaya minimal, README dengan tabel masalah-umum.
- `tools/spike/leptos.sh`: memeriksa `cargo`, target `wasm32-unknown-unknown`, `trunk`, dan
  server :3000; `--pasang` memasang prasyarat; `--cek` hanya memeriksa (dipakai di sandbox).
- **Tidak menyentuh aplikasi maupun CI**: crate punya `[workspace]` sendiri dan
  `exclude = ["spike/leptos"]` di `Cargo.toml` akar, jadi `cargo build --workspace` tidak
  pernah membutuhkan toolchain wasm32.
- **Jujur soal batas**: sandbox ini tanpa `cargo`/`rustup`/`trunk` dan tanpa akses crates.io,
  jadi spike **belum dikompilasi**. Lembar ukur (`docs/17` §5) sengaja kosong — diisi setelah
  dijalankan di laptop, bukan dikira-kira.
- Selanjutnya: jalankan `bash tools/spike/leptos.sh --pasang` lalu isi §5; keputusan promosi
  (CSP `wasm-unsafe-eval` untuk rute itu, langkah build WASM di CI + demo offline, e2e
  Playwright) baru diambil setelah angkanya ada.

## 2026-12-07 — README ditulis ulang untuk pemula (per OS + Docker + arsitektur)

- `README.md` disusun ulang: badge status CI, tiga jalur masuk (Docker / native per OS / demo
  sidang), arsitektur (2 diagram Mermaid: alur sistem & ketergantungan crate), tabel alur satu
  dokumen, pohon repo berikon, peta `make` ↔ perintah mentah, tabel verifikasi, dan 9 gejala
  masalah umum.
- Jalur **Docker** kini dijelaskan lengkap: `.env` (`COOKIE_SECURE=0`, `TRUST_PROXY=0` untuk
  HTTP lokal), `docker compose up -d --build`, `create-user` di dalam container, `extract-queue`,
  cadangan (`docker compose cp`), dan peringatan agar port tidak dibuka ke internet.
- Jalur **native** dirinci per OS (Ubuntu/Debian, Fedora, Arch, macOS, Windows/WSL 2) beserta
  jebakan yang benar-benar ada: lokasi `tessdata` berbeda di macOS, repo harus di `~/` WSL,
  dan `.env` **tidak** dibaca otomatis (`set -a; source .env; set +a`).
- Dua ketidaktepatan dokumen ikut dikoreksi: jumlah tabel `8 → 10` (termasuk `app_settings`
  dan `sessions`) di `docs/07`, `docs/11`, dan lampiran gambar.
- Angka uji dikutip dari CI: 58 + 114 + 12 + 49 + 28 + 9 + 118 = **388** uji unit/integrasi.

## 2026-12-07 — Tier 1 & 2: jejak profesional yang bisa diaudit

- **Lisensi**: `LICENSE` (MIT) ditambahkan; `Cargo.toml` kini juga memuat `repository` &
  `homepage`. Sebelumnya lisensi hanya disebut, tidak ada berkasnya.
- **Riwayat versi**: `CHANGELOG.md` (Keep a Changelog) dengan entri `0.1.0` dan `0.2.0` yang
  merangkum fitur, perbaikan, dan keamanan — dasar untuk tag/rilis.
- **Kontribusi**: `CONTRIBUTING.md`, `pull_request_template.md`, dua template Issue +
  `config.yml`, dan `dependabot.yml` (cargo, spike, pip, actions, docker).
- **Higiene repo**: `.gitattributes` (LF + binary/diff) dan `.editorconfig`.
- **Kebijakan dependensi**: `deny.toml` + job CI `lisensi & sumber dependensi` (cargo-deny).
  Menutup inkonsistensi lama: komentar `ci.yml` sudah menyebut `deny.toml` yang tidak ada.
- **Kontrak API**: `api/openapi.yaml` (5 path, 8 skema) + `tools/ci/cek_api.py` yang
  memvalidasi spesifikasi **dan** membandingkan path+metode dengan `web/mod.rs`;
  masuk ke `make verify-all` → job `make verify-all (tanpa Rust)`.
- **Cakupan uji**: job `cakupan uji (cargo-llvm-cov)` + artefak `lcov.info` + ringkasan di
  step summary. Ambang minimum **sengaja belum** ditetapkan sampai angka pertama terlihat.
- Dependensi Python bertambah: `pyyaml`, `openapi-spec-validator` (hanya untuk validasi kontrak).
- Verifikasi lokal: `python3 tools/ci/cek_api.py -v` → 5 path cocok, spesifikasi sah;
  `make verify-all` lulus; `ci.yml` di-parse sebagai YAML (10 job).

### Hasil pengukuran pertama (CI, bukan perkiraan)

| Metrik | Angka |
|---|---|
| Baris tercakup | 12 459 / 17 068 → **73,0 %** |
| Fungsi tercakup | 1 228 / 1 656 → **74,2 %** |
| Region tercakup | 10 051 / 14 150 → **71,0 %** |

Dua kegagalan awal job cakupan diperbaiki dengan menambahkan Poppler (prasyarat yang sama
dengan job `build + test`) — bukan dengan menurunkan cakupan yang diukur. Job cargo-deny juga
menemukan 6 *wildcard* pada dependensi internal; diperbaiki di sumbernya (`Cargo.toml`),
bukan dengan melonggarkan kebijakan.

### P2 — klaim menjadi bukti (2026-12-07)

- Uji reproduksibilitas dataset dijalankan dua kali dengan lingkungan **identik**: 89 dari 602
  berkas berbeda (88 `source.pdf` + `manifest.json`) — bukti bahwa penyebabnya timestamp, bukan
  versi library. Antara Pillow 12.3 dan 13.0: **nol** PNG berubah.
- `manifest.json` sekarang merekam versi library; `docs/04` §7 menjadi tabel bukti.
- Anotasi CI ditambahkan untuk `fmt`, jumlah peringatan `clippy`, dan cakupan per crate —
  supaya "bersih" dan "≥80 %" bisa diperiksa, bukan diasumsikan.

### Angka nyata dari anotasi CI (PR #14)

| Butir | Angka terukur |
|---|---|
| Cakupan `po-core` | setiap berkas ≥ 81,33 %; `money.rs`/`normalize.rs`/`npwp.rs`/`robustness.rs`/`supplier_match.rs` 100 % |
| Cakupan workspace | 73,00 % baris · 74,15 % fungsi · 71,03 % region |
| `cargo clippy` | exit 0, tetapi **73 baris peringatan** — klaim "bersih" dicabut dari dokumen |

| `cargo fmt --check` | **48 dari 55 berkas** belum sesuai format (290 potongan) |
| `cargo clippy` | exit 0, **73 baris peringatan** |

Angka `fmt` itu menjelaskan mengapa job ini dulu "penasihat": bukan karena satu-dua berkas,
tetapi karena hampir seluruh pohon. Menjadikannya memblokir tanpa membereskan format lebih
dulu hanya akan memerahkan semua PR.

## 2026-12-08 — format ditegakkan, bukan hanya dilaporkan

- Workflow `format` dijalankan sungguhan: 48 berkas (290 potongan) diformat, dibuktikan bersih
  oleh `cargo fmt --all -- --check` di run yang sama → PR #16.
- Run pertama gagal di langkah `push` (`--force-with-lease` stale). Diperbaiki di PR #17:
  `--force` + anotasi galat. Pelajarannya: alat baru harus dipakai sekali sebelum dipercaya.
- Job `lint` dipecah bobotnya: **fmt memblokir**, clippy masih penasihat (73 peringatan).
  Urutannya sengaja: bersihkan dulu, tegakkan kemudian.

### Clippy: 73 → 0 (2026-12-08)

Dibereskan per kategori, bukan per baris: 20 diagnostik mekanis (vec!/format! berlebih,
`field_reassign_with_default`, `needless_range_loop`, `repeat_n`, `is_multiple_of`,
`checked_div`), 2 tipe majemuk diberi alias `FieldScoreRow`, 3 fungsi 8-argumen diberi
`#[allow]` **beserta alasannya**, dan 2 fungsi yang hanya dipakai uji diberi
`#[allow(dead_code)]` dengan catatan.

Dua kesalahan yang ditemukan CI dan diperbaiki di saat itu juga (bukan dibiarkan):
- `&[b'x'; n]` dengan `n` runtime tidak sah — array berpanjang konstanta.
- `dirusak` dihapus dari struct padahal masih dipakai pembangun uji.

Setelah nol, job `lint` dijadikan memblokir dengan `-D warnings`.

## 2026-12-08 — Tier 3 (dua item pertama)

- **Pin action ke SHA**: 38 rujukan `uses:` di 3 workflow dipin; `tools/ci/cek_pin.py`
  menolak tag yang belum dipin dan mendokumentasikan satu pengecualian
  (`dtolnay/rust-toolchain`, karena nama ref adalah data). Masuk `make verify-all`.
- **SBOM CycloneDX 1.5** dari `Cargo.lock`: 302 komponen, 295 berhash SHA-256, tanpa toolchain
  dan tanpa jaringan. `tools/ci/cek_sbom.py` memeriksa bentuknya sebelum diunggah; artefak
  disimpan 90 hari. Perannya dijelaskan di `SECURITY.md`: audit menjawab *kerentanan*,
  deny menjawab *kebijakan*, SBOM menjawab *isi*.

## 2026-12-08 — Tier 3 lanjutan: kinerja & aksesibilitas

- **`make perf`** — biner `crates/po-core/src/bin/perf.rs`: p50/p95/p99 per tahap
  (deserialisasi, normalisasi, validasi V1–V8, skoring) pada dokumen 40 item, plus anggaran
  p95 yang membuat kemunduran besar langsung gagal. Job CI `kinerja p50/p95 (inti domain)`.
- **`make a11y`** — `tools/demo/aksesibilitas.py`: axe-core (WCAG 2.0/2.1 A & AA) pada
  `/login`, `/`, `/upload`, `/po`, `/po/:id`, `/po/:id/review`, memakai Chromium headless yang
  sudah dipakai job tangkapan layar. Hanya `serious`/`critical` yang memblokir; laporan JSON
  disimpan sebagai artefak. `make a11y-test` (self-test tanpa peramban) masuk `verify-all`.
- Keduanya menutup celah yang sama: selama ini semua uji menjawab "benarkah hasilnya?",
  tidak ada yang menjawab "berapa lama?" dan "bisakah dipakai?".

## 2026-12-08 — Lembar kerja pilot + pemeriksa CSV D4

- `docs/19-lembar-kerja-pilot.md`: prosedur 7 langkah (izin → anonimisasi → ground truth →
  waktu → SUS → hitung → tempel), termasuk hal yang harus ditulis apa adanya di naskah.
- `make d4-cek` (`tools/eval/cek_d4.py`): memeriksa bentuk `sus.csv` dan `waktu.csv` sebelum
  dihitung; khusus menolak PO yang hanya punya satu kondisi, karena uji berpasangan akan
  membuangnya tanpa pemberitahuan. `d4-cek-test` masuk `make verify-all`.

## 2026-12-08 — Audit menyeluruh + ambang cakupan

- `docs/20-audit-sistem.md`: pemisahan tegas antara yang **terbukti** CI, yang **hijau tetapi
  tidak membuktikan**, dan yang **tidak diperiksa**. 14 temuan dengan tingkat P0/P1/P2.
- **Ambang cakupan** (`.github/cakupan-minimum` = 71,5 %): sebelumnya job cakupan hanya
  melaporkan, dan terbukti cakupan turun 72,99 % → 71,93 % saat satu biner 300 baris
  ditambahkan, tanpa satu pun job merah.
- Uji untuk biner `perf` ditambahkan (statistik persentil, konsistensi aritmatika dokumen
  contoh) supaya penurunan cakupan tidak "diperbaiki" dengan menurunkan ambang.
- Klaim jumlah uji di README/progress dikoreksi 389 → 388 sesuai hitungan CI.

## 2026-12-09 — Rilis 0.2.0: kelola akun dari CLI & antrean otomatis

- **Petunjuk login diperbaiki.** Halaman login menyebut `admin@pengadaan.local` sebagai "akun
  contoh dari `db/seed.sql`" dan menyuruh mengganti "kata sandi contoh"; seed sebenarnya berisi
  `admin@example.com` dengan hash placeholder yang tidak bisa dipakai masuk. Kejadian nyata saat
  penyiapan Docker: satu jam dihabiskan mencoba akun yang tidak pernah ada.
- **CLI akun**: `po-app users` (tanpa hash sandi) dan `po-app reset-password --email …`
  (mencabut seluruh sesi akun itu). Sebelumnya satu-satunya cara memeriksa akun adalah membuka
  berkas SQLite dengan alat lain — tidak tersedia di image runtime.
- **Antrean jelas otomatis.** Halaman `/upload` tidak lagi menyuruh menyalin-tempel perintah
  `po-app extract …`; worker (`docker compose`) memproses antrean, interval 60 → 10 detik.
  Daftar PO menampilkan berapa berkas yang belum punya hasil ekstraksi.
- **Masalah (ditemukan oleh uji baru)**: setiap ekstraksi dulu menambah baris `attachments`;
  untuk berkas hasil unggahan web, job dipindahkan ke lampiran unggahan sehingga lampiran baru
  tertinggal tanpa job — dan `pending_uploads` memungutnya lagi tiap putaran worker. Berkas yang
  sama diekstrak berulang tanpa henti. Diperbaiki: `repo::create_job` memakai ulang lampiran
  dengan SHA-256 sama.
- **Masalah (ekosistem)**: `serde` 1.0.229 di-*yank* sehingga job RUSTSEC merah di semua cabang;
  dinaikkan ke 1.0.230 tanpa melunakkan `deny.toml`.
- Rilis: tag `v0.2.0` beserta catatan rilis yang merangkum 0.1.0 → 0.2.0.

## 2026-12-09 (lanjutan) — README diselaraskan, CSP `'none'`, HSTS, uji lapisan CLI

- **Pemicu**: analisa menyeluruh dimulai dari README (bukan dari kode). Enam klaim tidak cocok
  dengan kenyataan: jumlah uji, jumlah job CI, angka cakupan + "ambang belum ditetapkan", CSP
  yang disebut lebih ketat dari aslinya, Leptos 0.6 (aslinya 0.8), dan daftar dokumen 00–17
  (aslinya 00–20).
- **Dilakukan**:
  - README dikoreksi dengan angka dari anotasi CI: **408 uji**, `ci.yml` **13 job** (+
    `docker.yml`, + CodeQL), cakupan **73,32 % baris** / 75,29 % fungsi / 72,42 % region dengan
    ambang **71,5 %** yang memblokir.
  - **Resep cadangan diperbaiki.** `docker compose cp app:/data/app.db` berbahaya: database
    berjalan dalam WAL, commit terakhir bisa masih di `app.db-wal`, jadi salinan itu bisa
    kehilangan data tanpa galat. Diganti: `stop app worker` → `tar` seluruh volume → `start`.
  - CSP `script-src 'self' 'unsafe-inline'` → **`'none'`** (aplikasi 0 KB JS: tidak ada
    `<script>`, `onclick`, maupun `javascript:` di template produksi).
  - **HSTS** dipasang `deploy/Caddyfile` (`max-age=31536000`, tanpa `includeSubDomains`).
    Aplikasi tidak dapat memasangnya sendiri: ia tidak tahu apakah diakses lewat HTTPS.
  - `serve` kini **memperingatkan** bila `COOKIE_SECURE` mati padahal bind bukan loopback;
    `secure_flag()` dan peringatan membaca satu fungsi (`auth_mw::secure_aktif`).
  - **Uji lapisan CLI** (`tests/cli.rs` + parsing clap): `main.rs`/`cli.rs` sebelumnya 0 %
    cakupan — perintah operator tidak pernah dieksekusi uji. Hasil: `main.rs` 0 % → 28,12 %,
    `cli.rs` 0 % → 40 %, total uji 400 → 408.
- **Keputusan**: dokumen audit [`20`](20-audit-sistem.md) tidak ditulis ulang — ia bukti
  bertanggal; angka barunya ditambahkan sebagai §7 di dokumen itu, bukan menimpa §1.
- **Selanjutnya**: backup terjadwal + uji *restore*; jadikan aksesibilitas & kinerja wajib;
  uji konkurensi dua penulis (lihat `docs/20` §5).

## 2026-12-09 (lanjutan) — Cadangan yang benar-benar pernah dipulihkan

- **Pemicu**: `docs/14` masih menandai pemulihan ⬜ *"belum diuji: yang diuji hanya pembuatan
  cadangan"*. Cadangan yang belum pernah dipulihkan bukan cadangan, melainkan asumsi — dan
  README sempat menyuruh `docker compose cp app:/data/app.db`, yang justru kehilangan data
  karena WAL.
- **Dilakukan**:
  - `deploy/backup.sh`: hentikan penulis → salin **seluruh** volume → verifikasi arsip bisa
    dibaca dan memuat `app.db` → hidupkan lagi lewat `trap`; rotasi 7 arsip (`SIMPAN`).
    Nama volume diambil dari `docker compose config`, bukan `basename $PWD` — di CI keduanya
    berbeda (`rust-po-extract` vs `po-extract`), dan volume yang salah menghasilkan arsip
    kosong yang tetap terlihat berhasil.
  - `deploy/restore.sh`: menolak menimpa volume berisi tanpa `--paksa`, memulihkan ke volume
    kosong, memastikan `app.db` ada setelah ekstraksi.
  - **Uji di CI** (workflow `docker-image`): buat akun → cadangkan → **hapus volume** →
    pulihkan → akun harus ada lagi; pemulihan kedua harus ditolak tanpa `--paksa`.
  - `cek_docker.py` memeriksa skrip (S1–S9) dengan mutasi di `--self-test` (24 mutasi),
    supaya aturannya tidak bisa membusuk diam-diam.
- **Keputusan**: arsip tetap tinggal di mesin yang sama — skrip hanya mengingatkan untuk
  menyalinnya keluar. Menyalin otomatis ke object storage akan menambah kredensial dan
  ketergantungan yang tidak dapat diuji di sini.
- **Masalah (ditemukan saat menulis uji)**: pemeriksa statis menuduh `backup.sh` menyalin
  `app.db` karena **komentarnya** menyebut `cp /data/app.db` sebagai contoh yang salah.
  Diperbaiki: komentar dibuang sebelum pemeriksaan isi.
- **Selanjutnya**: kebijakan coba-ulang job ekstraksi yang gagal (`docs/20` §5), lalu uji
  konkurensi dua penulis.

## 2026-12-09 (lanjutan) — Job ekstraksi yang gagal tidak lagi buntu

- **Pemicu**: menemukan bahwa kegagalan ekstraksi bersifat final. `pending_uploads` hanya
  memilih lampiran yang belum punya job, dan `finish_job(..., 'failed')` membuat job permanen.
  Kegagalan sesaat (LLM 503 setelah retry internalnya habis) berarti berkas itu tidak akan
  pernah diproses lagi; operator hanya melihat "1 pekerjaan ekstraksi gagal" tanpa jalan keluar.
- **Dilakukan**:
  - Migrasi `0005_job_retry.sql`: kolom `extraction_jobs.next_attempt_at` + indeks
    `(status, next_attempt_at)`; `db/schema.sql` diselaraskan (paritas diperiksa alat).
  - `finish_job_gagal(pesan, boleh_ulang)`: kegagalan **layak ulang** (LLM 429/5xx, OCR
    kehabisan sumber daya) dijadwalkan 30 detik lalu 2 menit, berhenti setelah tiga kegagalan;
    kegagalan **permanen** (PDF terenkripsi, teks OCR terlalu pendek, keluaran model tidak
    sesuai skema) tidak diulang otomatis sama sekali.
  - Worker memungut job yang jatuh tempo (`perlu_dicoba_ulang`) dan mencetak "percobaan ke-N".
  - `po-app retry-failed`: satu kesempatan lagi per permintaan; dasbor menyebut perintah ini.
- **Bug lain yang ikut tertutup**: penolakan precheck E6 terjadi **sebelum** job dibuat,
  sehingga berkas terenkripsi dipungut worker setiap 10 detik selamanya. Job kini dicatat lebih
  dulu — penolakan pun punya jejak.
- **Keputusan**: jumlah kegagalan tidak disimpan sebagai kolom, melainkan dihitung dari riwayat
  job per lampiran. Satu sumber kebenaran yang tidak bisa menyimpang dari baris yang ada.
- **Selanjutnya**: uji konkurensi dua penulis; fixture respons provider nyata.

## 2026-12-09 (lanjutan) — Klaim konkurensi akhirnya diukur

- **Pemicu**: `docs/20` §3 butir 7 menyebut satu-satunya klaim arsitektur yang tidak pernah
  diuji: "WAL + `busy_timeout` 10 detik membuat `app` dan `worker` bisa menulis ke satu file
  SQLite". Selama tidak diukur, itu alasan yang masuk akal — bukan bukti.
- **Dilakukan**: `crates/po-db/tests/konkurensi.rs`, empat skenario dengan dua pool terpisah
  (SQLite mengunci di tingkat berkas, jadi setara dua proses): penulisan autocommit bersamaan,
  transaksi tulis-wajar, transaksi **baca-lalu-tulis** (bentuk `repo::create_job`, harus naik dari
  snapshot baca ke kunci tulis), dan pembaca yang tetap berjalan saat penulis aktif.
- **Yang diperiksa**: nol galat `SQLITE_BUSY`, jumlah baris tepat (tidak ada yang hilang),
  transaksi tidak pernah tersimpan sebagian, dan hitungan pembaca tidak pernah mundur.
- **Keputusan**: uji berjalan di `cargo test` (job `build + test`), bukan job terpisah — biayanya
  beberapa detik, dan kegagalannya harus memblokir PR seperti uji lain.
- **Selanjutnya**: fixture respons provider nyata; aksesibilitas & kinerja dijadikan wajib.

## 2026-12-09 (lanjutan) — Bentuk respons penyedia LLM akhirnya diuji apa adanya

- **Pemicu**: seluruh uji `po-llm` memakai JSON yang kita tulis sendiri, dari bentuk yang kita
  kira. Kalau OpenAI menambah medan atau Gemini mengirim `promptFeedback` alih-alih `candidates`,
  semuanya tetap hijau dan kegagalan baru muncul di server — saat dipakai, bukan saat commit.
- **Dilakukan**:
  - `crates/po-llm/tests/fixtures/*.json`: bentuk respons dari dokumentasi resmi
    (`chat.completions` dan `generateContent`), termasuk medan yang tidak kita pakai —
    `logprobs`, `service_tier`, `system_fingerprint`, `safetyRatings`, `promptTokensDetails`.
    Justru medan itu yang berubah lebih dulu.
  - Uji HTTP lokal (server TCP sekali pakai): membuktikan **kebijakan retry**, bukan
    konektivitas — tanpa jaringan luar dan tanpa kunci API.
  - Dua galat baru: `LlmError::Quota` (kuota habis, percobaan ulang tidak menolong) dan
    `LlmError::Refused` (model/filter menolak, beserta alasannya).
  - `parse_gemini_response` menyatukan jalur teks dan gambar yang sebelumnya dua salinan.
  - `LlmError::boleh_ulang()`: pipeline dulu menganggap **semua** galat LLM transien, jadi API
    key salah dan penolakan filter ikut dijadwalkan ulang sampai batas percobaan.
- **Temuan**: 429 `insufficient_quota` dulu dicoba ulang 3× dengan tidur 1+2+4 detik — tujuh
  detik per berkas untuk kegagalan yang pasti berulang. Penolakan model (`refusal`,
  `blockReason`) dulu tampil sebagai "jawaban model kosong", menyesatkan operator.
- **Selanjutnya**: aksesibilitas & kinerja dijadikan job wajib; `#![forbid(unsafe_code)]`;
  pembersihan `LoginLimiter`; metrik/request-id.

## 2026-12-10 — Aksesibilitas & kinerja: gerbang, bukan lagi pemberi sinyal

- **Pemicu**: `docs/20` §5 butir 5 — dua job ini berguna tetapi tidak memblokir apa pun, jadi
  regresi aksesibilitas/kinerja bisa masuk `main` tanpa ada yang menghalangi.
- **Dilakukan**:
  - Job `gerbang kualitas (wajib)` (`needs: [aksesibilitas, kinerja]`, `if: always()`) yang
    menolak `needs.*.result` selain `success`. Bentuk ini dipilih karena GitHub menganggap
    check `skipped` sebagai lulus — job sinyal yang berhenti bisa lolos diam-diam.
  - Job kinerja kini **membuktikan anggarannya menggigit**: harness dijalankan dengan anggaran
    negatif dan wajib keluar kode 1. Sebelumnya "p95 ≤ 25 ms" hanya komentar.
  - Self-test aksesibilitas **tidak** diduplikasi di job a11y: `make verify-all` sudah
    menjalankannya; uji yang sama dua kali hanya menambah waktu runner.
- **Buntu yang dicatat, bukan disembunyikan**: menambah `gerbang kualitas (wajib)` ke ruleset
  `proteksi-main` butuh admin repo; token sesi ini ditolak `403 Resource not accessible by
  integration`. Langkah kliknya ditulis di `CONTRIBUTING.md` dan README. Yang bisa dikerjakan
  tanpa admin — membuat gerbangnya ada, dan menguji bahwa gerbangnya bukan hiasan — sudah.
- **Selanjutnya**: `#7` `#![forbid(unsafe_code)]` di 7 crate; `#6` pembersihan `LoginLimiter`;
  `#8` uji `router()` in-process; `#9` `/metrics` + request-id.

## 2026-12-10 (lanjutan) — `#![forbid(unsafe_code)]` sebagai janji, bukan catatan

- **Dikerjakan**: atribut dipasang di **9 akar crate** — 6 `lib.rs`, 2 `main.rs` (po-app, eval),
  dan `src/bin/perf.rs`. Lima menit kerja, tetapi yang membuatnya bertahan adalah penjaganya.
- **Kenapa penjaga, bukan hanya atribut**: `lib.rs` dan `main.rs` adalah crate berbeda bagi
  `rustc`. Atribut di pustaka **tidak** melindungi biner; dan crate yang ditambahkan nanti tidak
  mewarisi apa pun — semuanya tetap hijau, janjinya hilang tanpa gejala.
  `tools/ci/cek_atribut.py` membaca `members` dari `Cargo.toml`, jadi cakupannya ikut tumbuh
  sendiri. Self-test-nya membangun workspace palsu (patuh / lupa / atribut hanya di lib) dan
  memastikan ketiganya dinilai benar.
- **Masuk** `make verify-all` (check wajib) — tanpa Rust, jadi tidak menambah waktu runner.
- **Selanjutnya**: `#6` `LoginLimiter` tanpa pembersihan; `#8` uji `router()` in-process;
  `#9` `/metrics` + request-id; `#10` E1–E4 provider nyata.

## 2026-12-10 (lanjutan) — Check wajib yang merah karena cermin apt, bukan karena kode

- **Gejala**: PR #42 tidak bisa digabung karena `cakupan uji (cargo-llvm-cov)` merah. Penyebabnya
  bukan uji: langkah `Alat pendukung (Poppler)` (`sudo apt-get update && install poppler-utils`)
  gagal sementara; langkah sesudahnya bahkan tidak dijalankan. Kejadian serupa sudah sekali
  menimpa `e2e web`.
- **Perbaikan**: keenam langkah Poppler di `ci.yml` kini (1) **melewati** pemasangan bila
  `pdftoppm` sudah ada di image runner, dan (2) mencoba ulang tiga kali dengan jeda 10/20/30
  detik sebelum gagal. Pesan `::warning::` menandai percobaan yang gagal supaya flake tetap
  terlihat, tidak disembunyikan sebagai sukses.
- **Kenapa ini penting**: check wajib yang merah karena infrastruktur melatih orang menekan
  "rerun" tanpa membaca — kebiasaan yang suatu hari akan melewatkan kegagalan sungguhan.
- **Selanjutnya**: `#6` `LoginLimiter` tanpa pembersihan; `#8` uji `router()` in-process;
  `#9` `/metrics` + request-id; `#10` E1–E4 provider nyata.

## 2026-12-10 (lanjutan) — Pembatas login: pembersihan yang ada tidak membatasi apa pun

- **Temuan**: `LoginLimiter` memang punya pembersihan, tetapi (1) hanya berjalan bila
  `len() > 4.096` dan hanya membuang entri **kedaluwarsa**, jadi peta yang penuh entri hidup
  terus memicu pemindaian penuh pada **setiap** percobaan login; (2) tidak ada batas jumlah
  kunci sama sekali; (3) kunci `ip|email` memuat email **tanpa batas panjang** — `maxlength`
  hanya di peramban. Penyerang bisa menentukan sendiri besar memori yang ditahan aplikasi
  selama 15 menit.
- **Perbaikan**: batas keras 8.192 kunci dengan pembuangan yang **terlama lebih dulu**; penyapuan
  teramortisasi (sekali per 512 sisipan, bukan setiap panggilan); email dipotong 120 karakter;
  IP dipotong 64. `jumlah_kunci()` diekspos untuk uji — dan nanti untuk `/metrics`.
- **Uji**: 3 uji baru — peta berhenti di batas keras; saat penuh entri hidup yang dibuang adalah
  kunci terlama dan kegagalan terbaru bertahan; panjang kunci terbatas walau emailnya 100.000
  karakter.
- **Selanjutnya**: `#8` uji `router()` in-process; `#9` `/metrics` + request-id; `#10` E1–E4
  provider nyata.

## 2026-12-10 (lanjutan) — `server.rs` akhirnya dijalankan, bukan hanya dikompilasi

- **Celah**: `tests/e2e_web.rs` memakai `tower::oneshot` — cepat dan deterministik, tetapi
  **tidak** membuka socket. Akibatnya tiga hal di `web/server.rs` tidak pernah dieksekusi:
  pengikatan `BIND_ADDR`, `into_make_service_with_connect_info`, dan
  `with_graceful_shutdown`. Yang kedua diam-diam mematikan pembatas login per IP: tanpa
  `ConnectInfo`, semua klien dianggap `"lokal"`.
- **Refaktor**: `serve` = `alamat_bind()` + `bind` + `sajikan(listener, app, mati)`. Future
  "kapan berhenti" disuntikkan, karena Ctrl+C tidak bisa dikirim ke satu tugas di dalam
  proses uji tanpa mematikan seluruh proses uji.
- **Uji**: pesan galat `BIND_ADDR` (menyebut nilai salah **dan** contoh yang benar), bentuk
  alamat sah, dan uji socket sungguhan — `ConnectInfo` berisi `127.0.0.1`, server berhenti
  setelah sinyal buatan, port tidak lagi menerima koneksi.
- **Biaya**: fitur tokio `io-util` + `sync` (tanpa crate baru); tidak ada dependensi uji
  tambahan — klien HTTP-nya ditulis seadanya di berkas uji.
- **Selanjutnya**: `#9` `/metrics` + request-id; `#10` E1–E4 provider nyata + 30 PO ground truth.

## 2026-12-10 (lanjutan) — `/metrics` + `request-id`: operasi akhirnya punya angka

- **Masalahnya**: `/healthz` hanya menjawab "hidup". "Seberapa banyak permintaan, berapa yang
  gagal, siapa yang sedang diblokir" hanya bisa ditebak. Dan tanpa `request-id`, satu halaman
  galat yang dilaporkan operator tidak bisa dicocokkan dengan baris log mana pun.
- **Dikerjakan** (`web/metrics.rs`): penghitung per kelas status (label hanya `2xx`…`5xx` —
  kode per rute akan meledakkan kardinalitas), umur proses, `po_login_diblokir_total`, dan
  `po_login_pembatas_kunci` (gauge dari `jumlah_kunci()` yang dibuat di PR #44). Middleware
  memberi `x-request-id`, mencatat satu baris log berisi id + metode + jalur + status, dan
  dipasang **paling luar** supaya jawaban 403/429/404/500 ikut terhitung.
- **Batas yang ditulis, bukan disembunyikan**: `/metrics` tanpa autentikasi (perayap tidak
  memegang sesi) dan isinya hanya angka; `docs/14` menyebutnya harus dibatasi di reverse proxy.
- **Uji**: 4 uji unit (`kelas_dari`, angka di `render`, tidak ada data pribadi di keluaran, id
  unik & sah sebagai header, middleware menghitung 2xx/4xx/5xx) dan 2 uji e2e (`/metrics` 200
  tanpa sesi + `x-request-id` unik; pemblokiran login terlihat di metrik).
- **Selanjutnya**: `#10` E1–E4 provider nyata + 30 PO ground truth.

## 2026-12-10 (lanjutan) — #10: yang bisa dikerjakan tanpa kunci API dan tanpa anotator

- **Kenyataan yang harus ditulis**: E1–E4 "provider nyata" butuh kunci API (tidak ada di sandbox
  ini dan tidak boleh dipalsukan), dan "30 PO ground truth" adalah **kerja manusia** — dokumen
  komersial yang dianonimkan lalu diisi manual, sengaja tidak di-commit. Keduanya tidak bisa
  diselesaikan dari sini, jadi tidak diklaim selesai.
- **Yang dikerjakan**: alat yang membuat sisanya terukur —
  `tools/eval/cek_ground_truth.py` (`make eval-siap`, `make eval-kesepakatan`).
  - menolak ground truth yang "JSON sah tetapi salah": uang float, tanggal non-ISO,
    `confidence` tersalin dari keluaran sistem, `po_number` duplikat;
  - melaporkan kesiapan E1–E4 baris per baris (dokumen vs sasaran 30, pasangan anotasi, kunci
    API, dataset sintetis) sehingga yang tersisa adalah daftar pekerjaan, bukan tebakan;
  - menghitung kesepakatan antar-anotator + Cohen's kappa, aturan yang sudah ditulis di
    `docs/06` tetapi belum punya alat.
- **Uji**: self-test membangun pohon ground truth palsu (sehat, float, tanggal salah,
  `confidence`, duplikat) dan pasangan anotasi (sepakat penuh → κ=1; setengah → 50%, κ=0;
  konstan → κ tak terdefinisi). Masuk `make verify-all`.
- **Sisa pekerjaan #10 (manusia/lingkungan)**: anonimkan ±30 PO nyata, isi `expected.json`,
  anotasi kedua untuk 5 dokumen, lalu jalankan E1–E4 dengan kunci API sungguhan.

## 2026-12-10 (lanjutan) — Gerbang kualitas resmi jadi check wajib ke-8

- `gerbang kualitas (wajib)` diaktifkan di ruleset `proteksi-main` (Settings → Rules → Rulesets).
  Diverifikasi lewat API: 8 check wajib, `bypass_actors` kosong, `strict_required_status_checks`
  aktif, 0 persetujuan, force-push tetap dilarang — tidak ada aturan lama yang bergeser.
- Artinya `aksesibilitas (axe-core)` dan `kinerja p50/p95` **sekarang benar-benar memblokir**
  penggabungan PR, tidak lagi sekadar berwarna merah di daftar.
- Dokumen yang tadinya jujur menulis "belum wajib / menunggu admin" diperbarui supaya tidak
  berbohong ke arah sebaliknya (README, CONTRIBUTING, docs/20 §2/§5/§7, CHANGELOG).

## 2026-12-10 (lanjutan) — "Batasi di proxy" akhirnya punya berkasnya

- **Celah kecil tapi memalukan**: PR #46 menambahkan `/metrics` tanpa autentikasi lalu menulis
  "wajib dibatasi di reverse proxy". Tidak ada satu baris pun di `deploy/Caddyfile` yang
  melakukannya — pembaca yang percaya dokumen akan menyebarkan metrik ke publik.
- **Dikerjakan**: matcher `@metrik_luar` di `deploy/Caddyfile` (`path /metrics` + `not remote_ip`
  untuk loopback & RFC1918) yang membalas `403`. Prometheus di host yang sama tetap mengambil
  lewat `127.0.0.1`.
- **Supaya tidak hilang diam-diam**: pemeriksaan baru `P4` di `tools/ci/cek_docker.py` plus
  **mutasi** — menghapus baris `not remote_ip` harus membuat self-test gagal (25 mutasi kini,
  semuanya terdeteksi).
- `docs/14` memuat perintah verifikasi dua baris (403 dari luar, 200 dari host) supaya yang
  membuktikannya bukan klaim dokumen.

## 2026-12-10 (lanjutan) — Pembatas login pindah ke Redis (pilihan pemilik repo)

- **Celah yang ditutup**: `LoginLimiter` hanya di memori proses — dua replika = dua kali
  jatah, `docker restart` = hitungan nol. Ini butuh keputusan pemilik repo (Redis vs tabel
  DB); dipilih **Redis**.
- **Klien RESP sendiri**, bukan crate `redis`: kebutuhannya `INCR`, `PEXPIRE`, `DEL`, `GET`,
  `PTTL`, dan sandbox ini bahkan tidak dapat mengunduh crate baru dari crates.io. Perilakunya
  dibuktikan dengan server Redis palsu di dalam uji unit (protokol dikirim/dibaca byte demi
  byte), bukan dengan klaim.
- **Keputusan yang dicatat jujur**: jendela Redis tetap (bisa 2× batas di batas jendela,
  berbeda dari versi memori yang geser); Redis tanpa AUTH karena tidak menerbitkan port;
  `rediss://` ditolak alih-alih menyambung tanpa TLS; galat Redis → jatuh ke memori +
  `po_login_pembatas_galat_total`, bukan membuka login.
- **Penjaga baru**: `cek_docker.py` C19–C23 (layanan redis ada, tanpa port, `appendonly`,
  healthcheck, `REDIS_URL` menunjuk nama layanan) + 3 mutasi; total 28 mutasi terdeteksi.
- **Utang kecil yang dibayar**: blok kode di `docs/14` yang rusak akibat PR #49 diperbaiki —
  dan itu menunjukkan belum ada pemeriksa pagar kode Markdown; kandidat berikutnya.

## 2026-12-10 (lanjutan) — Pemeriksa pagar kode Markdown

- **Asal-usul**: PR #49 merusak blok kode di `docs/14` (paragraf masuk ke dalam blok
  `bash`). Yang mencurigakan: tidak satu pun pemeriksaan berbunyi — tautan benar,
  jumlah pagar genap, dan `make verify-all` hijau.
- **Alat baru** `tools/ci/cek_pagar.py`: menelusuri pagar sesuai CommonMark (penutup harus
  ≥ pembuka dan tanpa info string), sehingga blok menggantung, pagar bersarang, dan bahasa
  salah ketik terdeteksi. 132 blok di 43 dokumen; `.claude/` dan `.github/` dilewati.
- **Dibuktikan bisa gagal**: `--self-test` membangun dokumen sehat (termasuk blok berpagar
  empat yang sah memuat pagar tiga di dalamnya) lalu merusaknya empat cara; keempatnya
  tertangkap.
- **Masuk `make verify-all`** lewat `make dokumen`, jadi ikut check wajib `make verify-all
  (tanpa Rust)` tanpa perlu mengubah ruleset.

## 2026-12-10 (lanjutan) — Publikasi GHCR merah tanpa penjelasan

- PR #33 menggabungkan publikasi image ke GHCR. Di `main` (`6f660f7`) langkah push gagal
  dengan `exit code 1` dan **tanpa anotasi**: stderr `docker` hanya masuk log job, dan log
  job tidak terbaca dari sesi ini (`results-receiver ... EOF`). Tombol "re-run" tidak akan
  menambah informasi apa pun.
- Perbaikan yang bisa dibuktikan sekarang adalah **keterbacaannya**: setiap langkah
  publikasi menangkap keluaran `docker` dan meneruskannya sebagai `::error::`, plus daftar
  image di runner dan petunjuk setelan `Workflow permissions`.
- Penyebab pastinya (izin token vs nama image vs disk) baru bisa dipastikan dari anotasi
  pada run berikutnya di `main`; menebaknya lebih dulu akan melanggar kebiasaan repo ini.

## 2026-12-10 (lanjutan) — GHCR: diagnostik menjawab pertanyaannya sendiri

- Run `d6fd3a0` di `main` gagal lagi, tetapi kini **dengan alasan**:
  `docker push sha-d6fd3a0: tag does not exist`. Penyebabnya kesalahan di PR #55: loop
  `docker push` menjalankan dua tag sementara hanya `latest` yang dibuat.
- Yang penting: anotasi yang sama menunjukkan `latest` **berhasil** didorong. Artinya
  `GITHUB_TOKEN` berwenang menulis paket, dan dugaan "Workflow permissions read-only"
  salah untuk repo ini. Kegagalan asli #33 tetap tanpa penjelasan karena tidak ada
  anotasi saat itu.
- Pelajaran yang dicatat: diagnostik bukan hanya untuk kegagalan lama — ia langsung
  menangkap kesalahan yang dibuat saat menambahkan diagnostik itu sendiri.

## 2026-12-10 (lanjutan) — GHCR bisa didorong, belum tentu bisa ditarik

- Setelah publikasi GHCR hijau, satu klaim di `docs/14` perlu diperiksa: `docker pull` pada
  paket yang baru dibuat. Paket GHCR dari `GITHUB_TOKEN` **lahir privat**, jadi perintah itu
  gagal untuk siapa pun selain pemilik sampai visibilitasnya diubah.
- Tidak bisa dipastikan dari sini (API paket menolak token otomasi: `403`), jadi dokumen
  ditulis dengan cara yang membuat pemilik repo bisa membuktikannya sendiri dalam dua
  perintah: `docker logout` lalu `docker pull` tanpa kredensial.

## 2026-12-10 (lanjutan) — Angka dokumentasi diawasi mesin

- Ditemukan saat membaca ulang: README "**408 uji**" vs CONTRIBUTING "389 uji" — dua angka
  berbeda untuk hal yang sama, dan `make verify-all` hijau. Angka lain ("14 job", "7 crate",
  "ambang 71,5 %") juga selama ini hanya dipercaya.
- `tools/ci/cek_angka.py`: memeriksa keempatnya. Tanpa log, ia sudah menangkap pertentangan
  antardokumen; dengan `--log '/tmp/test-*.log'` (dipakai CI setelah `cargo test per crate`)
  ia membandingkan dengan jumlah uji yang benar-benar dijalankan.
- `--self-test` merusak repo palsu lima cara (job, crate, silang dokumen, ambang, log) dan
  memastikan setiap kerusakan tertangkap.
- **Angka sebenarnya bergerak seiring uji baru**: 459 uji setelah #50, lalu 462 setelah tiga
  uji Redis sungguhan. Setiap kali, anotasi CI yang menyebut selisihnya — bukan tebakan.

## 2026-12-10 (lanjutan) — Bukti Redis: dari server palsu ke Redis sungguhan

- Celah yang saya tinggalkan di #50: bukti lintas-proses hanya dari server palsu. Server
  palsu membuktikan **protokol** klien, bukan perilaku Redis.
- Uji integrasi baru `crates/po-app/tests/redis_sungguhan.rs` berjalan di job `build + test`
  dengan layanan `redis:7-alpine`: dua instance berbagi hitungan, `PEXPIRE` benar-benar
  mengedaluwarsakan kunci (jendela 2 detik), dan Redis mati jatuh ke memori.
- Tanpa `PO_TEST_REDIS_URL` (mis. di laptop tanpa Redis) uji melewati diri sendiri dengan
  pesan — pola yang sama dengan uji Tesseract, bukan lulus diam-diam.

## 2026-12-10 (lanjutan) — Skill agen: paket ECC dipilih, bukan dipasang semua

- Aplikasi GitHub "ECC Tools" (`/apps/ecc-tools`) tidak dapat dipasang dari sandbox: token
  di sini adalah token instalasi app tanpa OAuth scope, dan pemasangan app butuh sesi
  peramban pemilik repo. Yang bisa dikerjakan sekarang: mengambil skill-nya langsung.
- Diambil 5 dari ~300 skill (`rust-patterns`, `rust-testing`, `redis-patterns`,
  `verification-loop`, `conventional-commit-review`) — verbatim, MIT, commit `88e768f`,
  di `.claude/skills/ecc/` dengan README berisi alasan pemilihan dan aturan repo yang
  menang atas isi skill.
- `docker-patterns` sengaja tidak diambil: `cek_docker.py` (93 pemeriksaan) + workflow
  `docker-image` sudah menguji apa yang skill itu sarankan, dan isinya berorientasi Node/TS.
