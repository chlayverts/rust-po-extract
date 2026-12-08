# 07 — Setup Proyek & Database

Panduan langkah demi langkah untuk **menjalankan proyek dari nol** di laptop Anda.
Kerjakan berurutan; setiap langkah punya cara memverifikasi bahwa hasilnya benar.

> **Catatan lingkungan:** dokumen ini ditulis agar bisa diikuti siapa pun (termasuk penguji).
> Sandbox tempat repo ini disiapkan tidak memiliki toolchain Rust dan tidak bisa mengakses
> crates.io; kompilasi & test Rust karena itu dijalankan di **GitHub Actions**
> (`.github/workflows/ci.yml`) dan statusnya hijau. Tetap ikuti §2–§3 di laptop Anda sendiri:
> lingkungan runner berbeda (tanpa Tesseract/Poppler/API key). Langkah Python/Database
> **sudah dijalankan dan diverifikasi** (lihat §5).

---

## 1. Prasyarat

| Kebutuhan | Versi | Untuk apa |
|---|---|---|
| Rust (rustup) | stable ≥ 1.80 | seluruh aplikasi |
| Tesseract OCR | ≥ 5.0 + `ind.traineddata` | modul `po-ocr` (Fase B) |
| Python | ≥ 3.10 | pembangun dataset & verifikator |
| SQLite | ≥ 3.35 | database (via `sqlx`) |
| Git | — | versi kode |

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup component add rustfmt clippy

# Tesseract + bahasa Indonesia
# Ubuntu/Debian
sudo apt install tesseract-ocr tesseract-ocr-ind libtesseract-dev libleptonica-dev clang
# macOS
brew install tesseract tesseract-lang
# Windows: gunakan WSL2 (paling mudah) atau installer UB-Mannheim + set TESSDATA_PREFIX
```

---

## 2. Clone & Setup Awal

```bash
git clone https://github.com/chlayverts/rust-po-extract.git
cd rust-po-extract

make setup          # pasang dependensi Python, buat .env, siapkan folder
```

`make setup` menjalankan:

```bash
python3 -m pip install -r tools/requirements.txt   # Pillow, reportlab
cp .env.example .env                               # konfigurasi lokal
mkdir -p data/uploads
```

Isi `.env` yang perlu diperhatikan:

```ini
DATABASE_URL=sqlite://db/app.db
UPLOAD_DIR=./data/uploads
TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata
LLM_PROVIDER=mock          # ganti ke openai/gemini/groq saat eksperimen daring
LLM_MODEL=gpt-4o-mini
OPENAI_API_KEY=            # JANGAN commit file .env
```

> **`po-app` membaca environment, bukan berkas `.env`.** Berkas itu dimuat otomatis hanya oleh
> `docker compose`; untuk jalur native, muat sendiri sebelum menjalankan perintah:
>
> ```bash
> set -a; source .env; set +a
> ```
>
> Tanpa ini, `.env` hanya berfungsi sebagai dokumentasi: `OCR_ENGINE=tesseract` di dalamnya
> tidak akan berpengaruh dan server tetap memakai `mock`.

---

## 3. Bangun Dataset Sintetis

```bash
make setup-py       # sekali saja: Pillow + reportlab (dipakai merender PDF/PNG)
make dataset        # ~15 detik, 200 dokumen (150 normal / 50 mendesak)
make dataset-verify # wajib: aritmatika, kelengkapan, keunikan, aturan V1–V8
```

`make dataset` aman diulang: ia melewati pembangunan hanya bila **manifest dan dokumennya
sama-sama ada**. Folder sisa yang kosong (mis. workspace yang ter-reset, atau build yang
berhenti di tengah) otomatis dibangun ulang — sebelumnya kondisi itu membuat perintah berhenti
dengan pesan "dataset sudah ada" padahal isinya kosong, lalu `make verify-all` gagal karena
`manifest.json` tidak ada. Bila ingin menimpa dataset yang sudah lengkap, pakai
`make dataset-force`.

`dataset-verify` menjalankan dua pemeriksa:

| Pemeriksa | Isi |
|---|---|
| `tools/dataset/verify.py` | hash berkas vs manifest, field wajib, aritmatika (subtotal/total/line), pajak 11%/12%-DPP, nomor PO unik & berpola, PDF bisa dibaca |
| `tools/dataset/check_validation_rules.py` | **mirror aturan V1–V8** dari `po-core` diterapkan ke seluruh ground truth — memastikan dataset konsisten dengan aturan sistemnya sendiri |

Keluaran:

```
data/synthetic/
├── documents/
│   ├── PO-0001/{source.pdf, expected.json, notes.md}
│   ├── PO-0025/{source.png, expected.json, notes.md}   # kategori scan
│   ├── PO-0039/{source.jpg, expected.json, notes.md}   # kategori foto HP
│   ├── PO-0150/{source.pdf, ...}                       # kategori digital (terakhir)
│   └── PO-0200/{source.jpg, ...}                       # kategori rusak
├── manifest.json     # daftar dokumen + hash + ground truth
└── seed.sql          # 200 PO siap dimuat ke database (termasuk prioritas)
```

Komposisi (lihat `docs/06` §1):

| Kategori | Jumlah | Sumber | Kesulitan |
|---|---|---|---|
| digital | 88 | PDF teks | salah pilih baris total (E-AGG) |
| scan | 52 | PNG 200 dpi | pemisah ribuan terbaca sebagai karakter |
| photo | 44 | JPG miring + bayangan | angka terpotong (E-OCR), kolom bergeser (E-SEG) |
| broken | 16 | JPG kontras rendah, terpotong | uji *graceful failure*, bukan akurasi |

Prioritas: **150 normal, 50 mendesak**. Ini bukan hiasan dataset — rasio itu yang dipakai
E7 untuk mengukur recall/precision deteksi prioritas, dan yang membuat urutan antrean
(mendesak dulu, lalu tanggal terbaru) bisa diperiksa, bukan sekadar diandaikan. Dokumen
normal tetap mencetak baris `Prioritas : Normal`, sehingga "tidak mendesak" punya bukti
tertulis — bukan kesimpulan dari ketiadaan label.

**Mengapa sintetis?** Ground truth dibangkitkan dari model data yang sama dengan dokumen,
sehingga bebas dari kesalahan anotasi manual. Konsekuensinya (tulis di BAB 3): kesalahan yang
terukur murni berasal dari OCR + LLM + normalisasi. Untuk generalisasi, tambahkan 20–30 PO asli
yang dianonimkan di `data/ground_truth/` (lihat README folder itu) dan laporkan **kedua** hasilnya.

Mengubah data:

```bash
python3 tools/dataset/build.py --force --seed 42   # dataset berbeda, tetap deterministik
python3 tools/dataset/build.py --count 12 --force  # dataset kecil untuk uji cepat
```

---

## 4. Bangun Database

Dua jalur, pilih sesuai situasi:

### 4a. Jalur Rust (utama)

```bash
cargo build --workspace
cargo run -p po-app -- migrate           # jalankan migrations/
cargo run -p po-app -- check             # verifikasi tabel + hitung baris
cargo run -p po-app -- seed-synthetic    # muat 200 PO sintetis
cargo run -p po-app -- seed              # tambah data contoh kecil (idempoten)
cargo run -p po-app -- status            # ringkasan per status
```

### 4b. Jalur Python (untuk verifikasi cepat / tanpa Rust)

```bash
make db          # bangun db/app.db: skema + db/seed.sql + data/synthetic/seed.sql
make db-verify   # periksa aritmatika, status, item, foreign key, integrity_check
```

`db/app.db` tidak disimpan di git. `make db-verify` membangunnya sekali bila belum ada,
sehingga `make verify-all` bisa langsung dijalankan di checkout bersih tanpa langkah manual.
`python3 tools/db/init_sqlite.py --verify-only` pada DB yang belum ada sekarang berhenti dengan
pesan yang jelas (bukan `sqlite3.OperationalError: no such table: users`); jalankan `make db`.

Jalur ini **tidak menggantikan** migrasi Rust; ia memverifikasi bahwa `db/schema.sql` dan
seed SQL benar-benar valid. Berguna di mesin yang belum punya Rust, dan sebagai jaring pengaman
di CI.

> **Penting sebelum menjalankan aplikasi.** `db/app.db` hasil `make db` berisi tabel tetapi
> **tidak** punya tabel catatan migrasi (`_sqlx_migrations`). Bila berkas itu dipakai
> `po-app serve`/`migrate`, sqlx mengira database masih kosong lalu menjalankan
> `0001_init.sql` di atas tabel yang sudah ada — galatnya berbunyi
> `table users already exists` dan mudah disalahartikan sebagai skema rusak.
>
> Jalan keluarnya satu perintah:
>
> ```bash
> make db-reset     # hapus db/app.db (jalur Python)
> make migrate      # bangun ulang lewat migrasi Rust
> ```
>
> Aplikasi kini juga mendeteksi keadaan ini dan menolak dengan pesan yang menyebutkan
> `make db-reset`, bukan meneruskan galat SQL mentah. Untuk demo sidang, `make demo`
> memakai database **terpisah** (`demo/demo.db`) yang selalu dibangun lewat migrasi Rust,
> jadi tidak terpengaruh.

### Struktur database

10 tabel (DDL lengkap: `db/schema.sql`): `users`, `suppliers`, `purchase_orders`,
`po_items`, `attachments`, `extraction_jobs`, `extraction_fields`, `audit_entries`,
`app_settings`, `sessions`.

Ringkasan:

```
users ──┐
        ├──< purchase_orders >── suppliers
        │         │
        │         └──< po_items
        │
        └──< extraction_jobs >── attachments
                  │
                  ├──< extraction_fields     (satu baris per field: confidence + bbox)
                  └──< audit_entries         (nilai mesin vs nilai final)
app_settings  (provider LLM, ambang confidence, versi prompt)
```

Konvensi yang **tidak boleh dilanggar**:

1. Semua nominal uang `INTEGER` (rupiah), bukan `REAL`.
2. Semua tanggal `TEXT` ISO-8601 (`YYYY-MM-DD`).
3. `po_number` unik (aturan V8 bergantung pada ini).
4. Setiap PO punya minimal satu item (dijamin transaksi di `po_db::repo::insert_po`).

---

## 5. Verifikasi: Apa yang Sudah Terbukti

Dijalankan di sandbox saat dokumen ini dibuat:

```text
$ python3 tools/dataset/verify.py
dokumen diperiksa : 54
kategori          : {'digital': 24, 'scan': 14, 'photo': 12, 'broken': 4}
nomor PO unik     : 54
total item        : 264
✔ dataset valid: aritmatika, unik, kelengkapan, dan hash konsisten

$ python3 tools/dataset/check_validation_rules.py
dokumen diperiksa : 54
temuan per aturan : tidak ada
✔ seluruh ground truth lolos V1–V8 (tanpa temuan kritis)

$ python3 tools/db/init_sqlite.py
tabel                   baris
-----------------------------
users                       3
suppliers                   8
purchase_orders           202
po_items                  921
attachments                 0
extraction_jobs             0
extraction_fields           0
audit_entries               1
✔ skema & data konsisten (202 PO diperiksa: subtotal, total, status, item)
```

`make db-verify` juga menjalankan `tools/db/check_schema_parity.py`, yang memastikan
`db/schema.sql` identik dengan bentuk akhir **seluruh** migrasi
(`0001_init.sql` + `0002_sessions.sql` + `0003_priority.sql`): 22 objek (10 tabel + 12
indeks) dan dua kolom hasil `ALTER TABLE` pada `purchase_orders` (`priority`,
`priority_source`). Tanpa pemeriksaan ini, dua sumber DDL mudah menyimpang tanpa
disadari — dan migrasi 0003 sempat menambah kolom yang hanya ada di `db/schema.sql`.

Pemeriksaan itu mencakup: `subtotal = Σ line_total`, `total = subtotal + pajak + ongkir − diskon`,
`line_total = qty × harga`, status sah, tidak ada PO tanpa item, tidak ada `line_no` duplikat,
`PRAGMA foreign_key_check`, dan `PRAGMA integrity_check`.

---

## 6. Menjalankan Uji

```bash
make test          # seluruh workspace (termasuk uji integrasi web)
make test-core     # hanya po-core (cepat, tanpa DB)
make e2e           # server sungguhan + curl: login → unggah → ekstraksi → review → setujui
```

`make e2e` menjalankan `tools/e2e/smoke.sh`: membangun biner, menyalakan `po-app serve`
di `127.0.0.1:3210`, lalu menjalankan alur inti dengan `curl` dan memeriksa hasilnya di
database. Ini satu-satunya uji yang membuktikan server **benar-benar menyala** dan cookie
sesi bertahan lintas permintaan. Butuh `curl` dan Poppler (`pdftotext`); OCR/LLM memakai
mode mock sehingga tidak perlu API key. Prasyarat Poppler:

```bash
sudo apt install poppler-utils     # Ubuntu/Debian
brew install poppler               # macOS
```

Uji integrasi Rust (`crates/po-app/tests/e2e_web.rs`) memakai router yang sama tetapi
tanpa membuka port (`tower::ServiceExt::oneshot`), sehingga ikut berjalan di `make test`
dan di CI tanpa risiko bentrok port.

Cakupan uji `po-core` (semuanya deterministik, tanpa API key):

| Modul | Yang diuji |
|---|---|
| `money` | `1.250.000,00`, `Rp 1.250.000,-`, `1,250,000.00`, `(1.500.000)`, "N/A" → `None` (bukan 0) |
| `date` | `20 November 2026`, `20/11/2026`, `20 Nop 2026`, `November 20, 2026`, `20/11/26`, noise jam/hari |
| `npwp` | format baku, idempoten, NIK 16 digit, 14/17 digit **ditolak** |
| `normalize` | nomor PO (`No. PO: PO/2026/00123` → `PO/2026/00123`), nama supplier, alias satuan |
| `schema` | JSON tidak lengkap, header tabel terbuang, fence markdown, aritmatika item |
| `validate` | V1–V8 termasuk kasus batas (selisih 1 rupiah tidak dianggap salah) |
| `confidence` | temuan kritis **tidak pernah** auto-accept walau OCR sempurna |
| `supplier_match` | NPWP > nama identik > fuzzy; vendor baru → `None` |

---

## 7. Pemecahan Masalah

| Gejala | Penyebab umum | Solusi |
|---|---|---|
| `error: no such command: sqlx` | belum install sqlx-cli | tidak dibutuhkan; cukup `cargo run -p po-app -- migrate` |
| `failed to open database db/app.db` | folder `db/` belum ada | `mkdir -p db`, atau jalankan `make db` |
| `UNIQUE constraint failed: purchase_orders.po_number` | seed dijalankan pada DB yang sudah berisi | seed sudah idempoten; bila masih muncul, hapus `db/app.db` lalu `make db` |
| `ModuleNotFoundError: reportlab` | dependensi Python belum dipasang | `make setup` |
| `leptess` gagal build | `libtesseract-dev`/`clang` belum ada | `sudo apt install libtesseract-dev libleptonica-dev clang` |
| Tesseract: `Failed loading language 'ind'` | `ind.traineddata` tidak ada | unduh dari repo `tessdata`, taruh di `TESSDATA_PREFIX` |
| `cargo` memakai memori besar saat build | `lto` + `codegen-units=1` pada profil release | gunakan `cargo build` (debug) saat pengembangan |

---

## 8. Langkah Berikutnya

Setup, database, dan dataset sudah siap. Yang belum ada:

1. **`po-ocr`** — Tesseract + `MockEngine` (Fase B1–B2).
2. **`po-llm`** — trait provider + OpenAI/Gemini/Groq + `MockProvider` (Fase B3–B4).
3. **Pipeline** — perangkai OCR → LLM → validasi → skor → simpan (Fase C3).
4. **Web** — Axum 0.7 SSR (HTML + `static/app.css`, tanpa JS/WASM), halaman `/po/:id/review` (Fase C6). Keputusan: `docs/16`.
5. **`eval`** — biner pengukuran akurasi per field (Fase D1).

Urutan dan estimasi waktu: `docs/05` §3.
