# 10 — Eksperimen, Pratinjau Dokumen, dan Antrean (Fase D)

Dokumen ini melengkapi `docs/09` (lapisan web) dan `docs/08` (pipeline). Isinya:

0. **Alat bantu D4** — SUS, waktu manual vs sistem, dan grafik BAB 5 (§3).

1. **Harness eksperimen E1–E6** — satu perintah per pertanyaan penelitian, dengan manifest
   yang membuat tabel BAB 5 dapat dilacak kembali ke berkasnya. Penomoran mengikuti
   `docs/06` §2: E1 kualitas OCR, E2 prompt, E3 model, E4 sumber teks, E5 validasi,
   E6 kalibrasi. `E0` adalah baseline internal, `E6b` kalibrasi pada data yang dirusak
   terkendali, dan `E7` deteksi prioritas — ketiganya tidak ada di tabel `docs/06` dan
   harus disebut apa adanya di naskah.
2. **Uji ketahanan berkas** (`cargo run -p eval -- robustness`) — perilaku sistem pada
   berkas buruk, diuji sebagai *aturan* bukan sebagai anekdot. Perintah ini **bukan**
   E6b: E6b sekarang berarti kalibrasi dengan `--fixture`, yang mengukur perilaku ambang
   ketika skor benar-benar menyebar.
3. **Pratinjau dokumen di halaman review** — gambar dokumen asli di samping form koreksi,
   termasuk cara server merakit PDF-nya sendiri tanpa dependensi baru.

Ditambah **antrean unggahan**, karena tanpa itu unggahan lewat web hanya menumpuk berkas.

---

## 1. Harness eksperimen

### 1.1 Masalah yang dicegah

Eksperimen skripsi paling sering kehilangan nilai karena tidak dapat direproduksi: hasil
"F1 0,88" tercatat, tetapi tidak ada yang tahu prompt versi mana, model mana, dan apakah
Tesseract aktif saat itu. Akibatnya penguji berhak mempertanyakan seluruh tabel.

Harness ini memaksa setiap percobaan menyimpan **manifest**:

```json
{
  "code": "E2",
  "label": "prompt=v1, model=gpt-4o-mini, ocr=default",
  "started_at": "2026-12-02T09:14:03+07:00",
  "finished_at": "2026-12-02T09:16:41+07:00",
  "dataset": "data/synthetic/documents",
  "documents": 200,
  "config": { "provider": "openai", "model": "gpt-4o-mini", "prompt": "v1", "ocr": "default", "mode": "real" },
  "environment": { "os": "linux", "tesseract_available": true, "poppler_available": true },
  "result": { "f1_micro": 0.871, "auto_accept_precision": 0.96, "...": "..." },
  "warnings": ["..."]
}
```

Manifest, `report.md`, `metrics.csv`, dan `details.csv` ditulis ke
`eval/experiments/<kode>-<label>/`. Tabel BAB 5 tinggal menyebutkan folder itu.

### 1.2 Perintah

```bash
# E0 — baseline internal (bukan salah satu eksperimen docs/06). Tanpa API key.
cargo run -p eval -- run --provider mock

# E0 dengan LLM sungguhan
OPENAI_API_KEY=... cargo run -p eval -- run --provider openai --model gpt-4o-mini

# E1 — kualitas OCR: Tesseract mentah vs Tesseract + preprocessing (CER/WER)
#      Butuh `tesseract`, `tesseract-ocr-ind`, dan `poppler-utils`.
cargo run -p eval -- compare --texts tesseract,tesseract-pre --provider openai

# E2 — prompt v1 vs v2 (butuh provider sungguhan; mock mengabaikan prompt)
OPENAI_API_KEY=... cargo run -p eval -- compare --provider openai --prompts v1,v2

# E3 — model A vs model B (F1 + token + biaya)
OPENAI_API_KEY=... cargo run -p eval -- compare --provider openai --models gpt-4o-mini,gpt-4o

# E4a — sumber teks: sintetis (batas atas LLM) vs teks OCR sungguhan
cargo run -p eval -- compare --texts synthetic,tesseract --provider openai

# E4b — pendekatan: OCR→LLM teks vs LLM multimodal langsung (butuh model vision)
cargo run -p eval -- compare --inputs teks,gambar --provider openai --model gpt-4o

# E5 — khasiat validasi: V1–V8 aktif vs dimatikan
cargo run -p eval -- compare --validate on,off --provider openai

# E6 — kalibrasi ambang keyakinan (presisi auto-accept)
cargo run -p eval -- calibrate --provider openai --model gpt-4o-mini

# E6 — kalibrasi pada data yang **sengaja dirusak**, agar skor benar-benar menyebar
#      (tanpa `--fixture`, semua dokumen mendarat di skor yang hampir sama dan sapuan
#      ambang hanya menghasilkan baris identik — laporan akan memperingatkan hal itu)
cargo run -p eval -- calibrate --provider mock --fixture \
    --drop-field 0.10 --digit-flip 0.10 --out eval/fixture

# Uji ketahanan berkas (dulu disebut E6b di dokumen ini; sekarang E6b dipakai untuk
# kalibrasi-fixture di atas, dan perintah ini berdiri sendiri sebagai uji berkas buruk)
cargo run -p eval -- robustness

# Ringkasan semua percobaan yang pernah dijalankan
cargo run -p eval -- experiments
```

Perilaku lama tetap berlaku: `cargo run -p eval -- --provider mock` (tanpa subperintah)
menjalankan baseline E0 dan menulis `eval/report.md` seperti sebelumnya.

### 1.2a Sumber teks — jangan dicampur

Angka F1 hanya bermakna bila sumber teksnya disebut. `--ocr` (global) memilih satu untuk
seluruh percobaan, sedangkan `compare --texts a,b` menyapu beberapa sekaligus:

| Nilai | Yang terjadi | Untuk apa |
|---|---|---|
| `synthetic` | teks dibangun dari ground truth | batas atas kualitas LLM; **tidak** mengukur OCR |
| `auto` (default) | `source.txt` bila ada, selain itu sintetis | menjalankan dataset tanpa Tesseract |
| `tesseract` | PDF digital → `pdftotext`; pindaian → `pdftoppm` → Tesseract | jalur sistem sebenarnya |
| `tesseract-pre` | sama, ditambah grayscale → regang kontras → deskew → Otsu | pembanding E1 |

Laporan mencantumkan **asal teks per dokumen**, jumlah sampel CER/WER, dan rata-rata
kemiringan yang dikoreksi. Tanpa itu, "F1 0,95" bisa berasal dari ground truth yang dibaca
ulang — kesalahan yang tidak akan lolos saat sidang.

Jalur **multimodal** (`--input gambar`) tidak memakai OCR sama sekali; gambarnya dikirim
langsung ke model vision (OpenAI `image_url`, Gemini `inline_data`). Karena tidak ada langkah
OCR yang bisa dinilai, laporan untuk jalur ini **tidak** memuat CER/WER — mencatat 0 akan
tampak seperti OCR sempurna. Provider yang tidak mendukung vision menolak dengan pesan
eksplisit, bukan menjawab dari teks kosong.

### 1.2b Kalibrasi harus satu jalur dengan produksi

`eval calibrate` memakai `po_core::confidence::score_document_fields` — fungsi yang **sama**
dengan `pipeline::analyze_output`. Sebelumnya biner `eval` punya aturan sendiri ("ada
`total_amount` → auto-accept"), sehingga tabel kalibrasi mengukur aturan yang tidak pernah
dipakai sistem. Kesalahan seperti ini tidak terlihat dari angka: presisi 100% bisa benar di
laporan dan salah tentang sistem.

### 1.3 Tafsir otomatis (agar tidak salah menyimpulkan)

Setiap laporan diberi bagian **"Tafsir wajib"** yang dihasilkan dari data, bukan dari niat
penulis. Peringatan yang mungkin muncul:

| Kondisi | Peringatan yang ditulis |
|---|---|
| Ada baris memakai `mock`/`fixture` | angka ini baseline pembanding, **bukan** hasil LLM |
| F1 = 1.000 | periksa apakah hanya PDF digital yang dievaluasi (mengukur parser, bukan OCR) |
| Semua baris F1 identik | variabel yang diubah tidak berpengaruh, atau provider mengabaikan parameter |
| Ada auto-accept yang salah | temuan inti E6: naikkan ambang atau perbaiki validasi |
| Ada baris `skipped` | percobaan tidak berjalan (mis. tanpa Tesseract); sel kosong tetap dilaporkan |
| Ada temuan kritis lolos | validasi dimatikan (kondisi kontrol E5), bukan konfigurasi produksi |

Peringatan lingkungan juga otomatis: bila Tesseract tidak ada, hasil hanya mencerminkan PDF
digital — dan itu ditulis di laporan, bukan disembunyikan.

### 1.4 Batas yang jujur

- E2/E3 **tidak bermakna** dengan `mock`: keluaran mock deterministik dan tidak membaca
  prompt. Harness menandainya sebagai peringatan, bukan menganggapnya hasil.
- E1/E4 menuntut Tesseract + Poppler. Bila tidak ada, barisnya ditandai `skipped`
  **dengan alasan tertulis** di tabel — bukan dihapus diam-diam.
- E5 **bukan** sekadar "F1 dengan/tanpa validasi". Validasi tidak memperbaiki nilai hasil
  ekstraksi, sehingga F1 hampir tidak berubah; yang diukur adalah berapa temuan kritis yang
  lolos ke penyimpanan ketika validasi dimatikan (`report.md` bagian *Khasiat Validasi*).
- Semua angka tetap bergantung pada dataset. Dataset sintetis 200 dokumen (150 normal,
  50 mendesak) tidak mewakili seluruh variasi PO nyata — ini batasan penelitian, bukan
  cacat alat.

---

## 2. Uji ketahanan berkas (perintah `robustness`)

### 2.1 Prinsip

Sistem yang baik **menolak** berkas buruk dengan pesan yang dapat ditindaklanjuti, bukan
"berhasil" mengekstraksi sampah. Karena itu setiap kasus punya kode stabil dan pesan yang
menyebutkan langkah perbaikan.

Implementasinya satu fungsi di `po-core::robustness` yang dipakai **tiga tempat**:

| Pemakai | Kapan |
|---|---|
| halaman `/upload` | sebelum berkas disimpan |
| `run_job` (pipeline) | sebelum OCR/LLM dipanggil |
| `eval robustness` | sebagai kasus uji |

Karena aturannya satu sumber, pesan galat di web dan CLI tidak bisa berbeda.

### 2.2 Kasus yang diuji

| Kasus | Kode | Perilaku |
|---|---|---|
| Berkas 0 byte | `E6-EMPTY` | ditolak |
| Berkas > 20 MB | `E6-TOO-LARGE` | ditolak, disebutkan batasnya |
| DOCX / ZIP / teks biasa | `E6-UNKNOWN-TYPE` | ditolak, "ekspor ulang dari sumber aslinya" |
| Nama `.pdf` tetapi isinya PNG | — | **diterima sebagai PNG** (jenis dibaca dari isi) |
| PDF terenkripsi kata sandi | `E6-ENCRYPTED` | ditolak sebelum pipeline, saran "simpan ulang tanpa proteksi" |
| PDF tanpa `%%EOF` | `ok` | tetap dicoba, operator diberi catatan "unduhan terpotong" |
| Berkas < 8 KB | `ok` | catatan "teks kemungkinan tidak terbaca" |
| PDF > 15 halaman | `E6-TOO-MANY-PAGES` | ditolak, saran pisahkan berkas |
| Berkas hilang dari disk | `E6-UNREADABLE` | ditolak, bukan panic |

Satu keputusan yang disengaja: **jenis berkas ditentukan dari isi (magic bytes), bukan
ekstensi**. Ekstensi mudah dipalsukan, dan kesalahan jenis adalah sumber pesan galat yang
membingungkan ("PDF rusak" padahal berkasnya PNG).

### 2.3 Menjalankan

```bash
cargo run -p eval -- robustness
# → eval/experiments/e6-robustness/report.md
```

Biner ini tidak memanggil LLM sama sekali (biaya nol) sehingga dapat dijalankan berkali-kali
saat menulis BAB 5.

---

## 3. Pratinjau dokumen di halaman review

### 3.1 Masalah

Sebelum ini, operator mengoreksi angka di form sambil **mengingat** tampilan PO. Itu sumber
kesalahan yang tidak perlu, dan juga melemahkan klaim human-in-the-loop: koreksi tanpa
dokumen acuan bukan verifikasi.

### 3.2 Solusi

Halaman `/po/:id/review` kini dua kolom: dokumen di kiri (sticky), form di kanan.

```
┌───────────────────────┬──────────────────────────────┐
│ Dokumen asli  [Unduh] │ Nomor PO   [mesin 0.97] [___] │
│ ┌───────────────────┐ │ Tanggal    [mesin 0.99] [___] │
│ │                   │ │ Subtotal   [mesin 0.88] [___] │
│ │  (iframe PDF)     │ │ Total      [mesin 0.91] [___] │
│ │                   │ │ ── item ──                    │
│ └───────────────────┘ │ [Simpan koreksi]              │
└───────────────────────┴──────────────────────────────┘
```

Endpoint baru:

| Rute | Isi |
|---|---|
| `GET /po/:id/document` | `inline` — untuk `<iframe>` |
| `GET /po/:id/document/download` | `attachment` — untuk arsip |

Keduanya **wajib login**: berkas PO memuat data pengadaan.

### 3.3 Cara server menyiapkan berkas

```text
job → attachment_id → attachments.file_path → data/uploads/<sha>.<ext>
   ├─ PDF   → dikirim apa adanya
   ├─ PNG   → dikirim langsung sebagai image/png (peramban menampilkan)
   └─ JPEG  → dirangkai menjadi PDF satu halaman oleh `pdf_merge`
```

**Mengapa merakit PDF sendiri, bukan memakai crate?** Kebutuhannya satu halaman berisi satu
gambar. Menambah crate PDF (dan rantai dependensinya) untuk itu tidak sepadan, dan risiko
kode yang belum pernah dikompilasi lebih besar. `pdf_merge` menulis sekitar 120 baris:
objek catalog/pages/page/contents/image + tabel xref.

Bagian yang paling mudah salah adalah **tabel xref**: offset meleset satu byte membuat PDF
tampil kosong **tanpa pesan galat**. Karena itu ada test yang membaca kembali
`startxref`, mem-parse offset, lalu memastikan setiap offset menunjuk ke `N 0 obj` yang
benar. Logika yang sama juga diperiksa di mirror Python (`tools/web/preview_web.py`) dan
hasilnya divalidasi dengan `pypdf` (1 halaman, MediaBox A4, XObject `/Im0` terdaftar).

`templates/blank.pdf` (1 halaman A4 kosong, 741 byte) ikut di-commit sebagai acuan struktur
dan diperiksa `verify_template` saat test — bila berkas itu hilang, test gagal, bukan
pratinjau rusak diam-diam.

### 3.4 Batas

- Pratinjau hanya **halaman pertama** untuk berkas gambar (satu gambar = satu halaman).
- PDF multi-halaman dikirim utuh; PDF hasil pindai yang perlu OCR **tidak** dirasterisasi di
  jalur pratinjau (itu tugas `po-ocr::pdf::rasterize` saat ekstraksi) — jika berkas scan
  tidak tampil di peramban, gunakan tombol **Unduh**.
- Belum ada penyorotan kotak (`bbox`) hasil ekstraksi di atas gambar. Kolom `bbox_x0..y1`
  sudah ada di skema, tetapi belum diisi pipeline; ini pekerjaan pengembangan berikutnya.

---

## 4. Antrean unggahan

### 4.1 Alur lengkap

```bash
# 1. unggah lewat /upload  → tersimpan sebagai data/uploads/<sha256>.<ext>
#    dan tercatat di tabel attachments (tanpa job)
# 2. proses antrean
cargo run -p po-app -- extract-queue --limit 10
#    → untuk setiap lampiran tanpa job: OCR → LLM → validasi → simpan
# 3. tinjau
cargo run -p po-app -- serve   # /po?status=needs_review
```

`extract-queue` memakai fungsi ekstraksi yang **sama** dengan `extract` — tidak ada jalur
kode kedua yang perlu diuji terpisah.

### 4.2 Satu perbaikan penting: lampiran ganda

Sebelum ini, berkas yang diunggah lewat web lalu diekstraksi menghasilkan **dua** baris
`attachments` (satu dari unggahan, satu dari `create_job`). Akibatnya pratinjau bisa
menunjuk salinan yang salah. Perbaikannya:

- `pipeline::run_job` mencari lampiran tertua dengan SHA-256 yang sama
  (`oldest_attachment_by_sha`) dan mengaitkan job ke lampiran itu (`link_job_attachment`);
- pencarian memilih **yang tertua**, karena yang baru saja dibuat adalah salinan milik job
  ini sendiri.

Test yang menjaga: `eval robustness` + mirror Python bagian "antrean" (3 lampiran, 1 punya
job → antrean = 2).

---

## 5. Yang harus dijalankan di laptop

Sandbox pengembangan tidak memiliki `cargo`, jadi seluruh kode di dokumen ini **belum
dikompilasi**. Urutan yang disarankan:

```bash
cargo check --workspace          # laporkan galat pertama yang muncul
cargo test --workspace           # ±235 unit test
cargo run -p eval -- robustness  # E6, tanpa API key
cargo run -p eval -- run --provider mock
cargo run -p po-app -- migrate && cargo run -p po-app -- seed-synthetic
cargo run -p po-app -- serve     # uji pratinjau: buka /po/1/review
```

Bila `cargo check` gagal, kirimkan pesan galatnya. Perbaikan yang mungkin diperlukan biasanya
berupa penyesuaian tanda tangan API crate (mis. `axum::body::Body`, `HeaderValue`), bukan
perubahan desain.

---

## 6. Ringkasan bukti untuk BAB 5

| Klaim | Bukti |
|---|---|
| Setiap percobaan tercatat lengkap | `eval/src/experiments.rs` (`Manifest`, `Environment`) + test `manifest_ditulis_lengkap` |
| Angka mencurigakan diberi peringatan otomatis | `interpret()` + 4 test (mock, F1=1.000, identik, auto-accept salah) |
| Berkas buruk ditolak dengan pesan jelas | `po-core::robustness` + 11 test + `eval robustness` |
| Jenis berkas dibaca dari isi, bukan ekstensi | test `ekstensi_menyesatkan_tidak_menipu` |
| Aturan ukuran/tipe tidak bercabang | `upload.rs::batas_ukuran_web_sama_dengan_aturan_bersama` |
| Pratinjau PDF valid (xref benar) | `pdf_merge::offset_xref_menunjuk_ke_objek_yang_benar` + validasi `pypdf` |
| Pratinjau tidak dapat diakses tanpa login | `document.rs::po_document` (cek sesi sebelum membaca berkas) |
| Antrean tidak memproses berkas ganda | `oldest_attachment_by_sha` + mirror Python bagian antrean |

---

## 3. Uji Pengguna (D4): SUS, waktu, dan grafik

Angka D4 berasal dari manusia (kuesioner & stopwatch), bukan dari aplikasi. Karena itu
alatnya **tidak** ditempatkan di biner `eval`: yang dibutuhkan hanya menyimpan jawaban,
menghitung, dan menggambar. Skrip `tools/eval/d4_pengguna.py` melakukan tiga hal itu tanpa
dependensi tambahan (matplotlib opsional).

### 3.1 Alur kerja

```bash
# 1. Templat CSV + kuesioner siap cetak (SUS Bahasa Indonesia, 10 item)
make d4-contoh            # → eval/d4/{sus.csv, waktu.csv, kuesioner-sus.md}

# 2. Isi sus.csv: satu baris per responden, q1..q10 skala 1–5
make d4-sus               # → eval/d4/sus.md  (skor per responden, rata-rata, CI 95%, kelas)

# 3. Isi waktu.csv: skenario manual|sistem, satu baris per PO
make d4-waktu             # → eval/d4/waktu.md (rata-rata, penghematan, Wilcoxon)

# 4. Grafik F1 dari hasil `eval compare`
make d4-grafik            # → eval/d4/grafik-f1.csv (+ PNG bila matplotlib ada)
```

Isi `eval/d4/` sengaja **diabaikan git** (`.gitignore`): berkasnya memuat jawaban responden
nyata. Yang disimpan di repositori hanyalah templat dan skripnya.

`make d4-test` menjalankan uji mandiri (SUS netral = 50, SUS sempurna = 100, Wilcoxon,
parser tabel). Ikut dijalankan `make verify-all`.

### 3.2 Rumus yang dipakai (dan mengapa)

| Bagian | Rumus | Alasan |
|---|---|---|
| Skor SUS | item ganjil `x−1`, item genap `5−x`, jumlah × 2,5 | aturan Brooke (1996); tanpa pembalikan, item negatif akan menaikkan skor |
| Interpretasi | ≥85 excellent, ≥72 good, ≥52 OK, <52 poor | adjective rating Bangor dkk.; rata-rata industri ± 68 (Sauro) |
| Pembanding waktu | rata-rata detik per PO, manual vs sistem (**termasuk koreksi**) | waktu sistem tanpa koreksi mengandaikan ekstraksi selalu benar |
| Uji beda | Wilcoxon signed-rank (aproksimasi normal, berpasangan per nomor PO) | data waktu miring dan n kecil; uji-t tidak layak |

### 3.3 Jebakan yang dicegah alat ini

- **Jawaban 0/6 ditolak**, bukan dibulatkan: nilai di luar 1–5 hampir selalu berarti
  responden salah membaca skala, dan membulatkannya diam-diam merusak seluruh rata-rata.
- **Jumlah responden selalu dicetak** bersama peringatan "5–10 responden" — SUS dengan 3
  orang tidak boleh ditulis seolah mewakili populasi.
- **Pasangan uji dicocokkan per nomor PO.** Membandingkan rata-rata seluruh dokumen tanpa
  berpasangan akan mengaburkan bahwa yang diukur adalah dokumen yang sama.
- **Grafik dibuat dari `comparison.md`**, bukan dari perhitungan ulang: bila alat grafik
  punya rumus sendiri, gambar di BAB 5 bisa berbeda dari tabel di teks.
- Bila waktu koreksi > 60 detik/PO, laporan menyebutnya sebagai temuan (antarmuka review
  masih menghambat), bukan menyembunyikannya di balik angka "sistem lebih cepat".

### 3.4 Batas jujur

- SUS dengan responden yang seluruh jawabannya seragam (semua 1 atau semua 5) tetap dihitung,
  tetapi laporan meminta pemeriksaan ulang — pola itu sering menandakan kuesioner tidak dibaca.
- Uji Wilcoxon memakai aproksimasi normal; untuk n < 5 skrip **tidak** menjalankan uji dan
  menuliskannya, karena nilai p dari aproksimasi dengan n sangat kecil tidak dapat dipercaya.
- Waktu manual sangat bergantung pada kecepatan mengetik responden; siapa respondennya harus
  ditulis di BAB 5.

### 3.5 Menjalankan eksperimen E1–E6 dalam satu perintah

Satu variabel per percobaan — inilah yang membuat BAB 5 dapat dipertanggungjawabkan.

| Perintah | Variabel yang diubah | Butuh |
|---|---|---|
| `make eval-mock` | — (baseline E0) | — |
| `make eval-ocr` | sumber teks: `tesseract` vs `tesseract-pre` | Tesseract + `tesseract-ocr-ind` |
| `make eval-prompt` | prompt: `v1` vs `v2` | `OPENAI_API_KEY` |
| `make eval-model` | model: `MODELS` (default `gpt-4o-mini,gpt-4o`) | `OPENAI_API_KEY` |
| `make eval-input` | masukan: `teks` vs `gambar` (multimodal) | `OPENAI_API_KEY` + model vision |
| `make eval-validate` | validasi V1–V8: `on` vs `off` | `OPENAI_API_KEY` |
| `make eval-calibrate` | ambang keyakinan `THRESHOLDS` | `OPENAI_API_KEY` |

Target yang memerlukan API key **menolak berjalan tanpanya** (`OPENAI_API_KEY belum diset`).
Ini disengaja: menjalankan percobaan prompt/model dengan provider `mock` menghasilkan tabel
yang tampak sah padahal tidak mengukur apa pun, dan kesalahan seperti itu baru ketahuan saat
sidang. Untuk angka tanpa API key tersedia `make eval-mock` dan `make eval-preview`.

### 3.6 Ringkasan seluruh manifest

`make eval-summary` (`eval experiments`) membaca semua `eval/experiments/*/manifest.json`
lalu menulis `eval/experiments/summary.md`:

- kolom **Dokumen** ikut ditampilkan supaya F1 dari 20 dan dari 24 dokumen tidak
  dibandingkan seolah setara;
- baris E6/kalibrasi dan percobaan yang dilewati bertanda `—`/`dilewati`, **bukan** F1 0.000
  (angka nol di tabel akan terbaca sebagai "model gagal total");
- peringatan dari seluruh manifest dikumpulkan satu kali di bagian akhir — itulah bahan
  "batasan penelitian" untuk BAB 5, bukan kalimat yang dikarang saat menulis.
