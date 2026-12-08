# 11 — Kerangka Penulisan BAB 4 & BAB 5

Dokumen ini menjawab satu pertanyaan: **dari kode dan hasil percobaan yang sudah ada,
bagian mana yang menjadi isi tiap subbab skripsi, dan dari mana angkanya diambil?**

Prinsipnya satu: **tidak ada angka yang diketik tangan.** Semua tabel dibangkitkan
`make bab5` dari `eval/metrics.csv` dan `eval/experiments/*/manifest.json`. Yang Anda
tulis adalah kalimat penghubung dan tafsirnya.

---

## 1. Pembagian: mana ke BAB 4, mana ke BAB 5

| Pertanyaan penguji | Jawabannya ada di | Berkas bukti |
|---|---|---|
| "Sistemnya dibangun bagaimana?" | BAB 4 | `crates/`, `db/schema.sql`, `docs/02`, `docs/09` |
| "Kenapa memilih Rust / Axum / SQLite?" | BAB 4 (§ keputusan teknis) | `docs/02`, `docs/04` |
| "Aturan validasinya apa saja?" | BAB 4 + BAB 3 | `docs/03`, `crates/po-core/src/validate.rs` |
| "Apakah benar-benar jalan?" | BAB 4 (§ pengujian) | CI 4 job hijau, `make e2e`, 312 test |
| "Akurasinya berapa?" | BAB 5 | `eval/metrics.csv`, `docs/bab5/bab5-bahan.md` |
| "Dibanding apa?" | BAB 5 | `eval/experiments/*/manifest.json` + `comparison.md` |
| "Apa batasannya?" | BAB 5 (§ keterbatasan) | otomatis dari `warnings` manifest |

Aturan pembagian yang saya pakai: **BAB 4 menjawab "bisa/tidak bisa", BAB 5 menjawab
"seberapa baik".** Jangan menaruh tabel F1 di BAB 4, dan jangan menaruh kutipan kode di BAB 5.

---

## 2. Kerangka BAB 4 — Implementasi

### 4.1 Gambaran umum sistem
Isi: satu paragraf alur lima langkah (unggah → OCR → LLM → validasi → review manusia),
lalu **Gambar g4-1** (arsitektur 7 crate). Rujuk `docs/02`.

Kalimat yang aman: *"Sistem dipecah menjadi tujuh crate dengan tanggung jawab tunggal,
sehingga aturan bisnis (`po-core`) dapat diuji tanpa basis data, OCR, maupun jaringan."*

### 4.2 Lingkungan pengembangan
Isi tabel: OS, versi Rust (`rust-toolchain.toml`), SQLite, Tesseract, Poppler, versi prompt.
Ambil dari `docs/07` §1 dan `manifest.json` → `environment`.

**Penting:** sebutkan bahwa Tesseract **opsional** dan uji CI berjalan dengan OCR mock.
Ini bukan kelemahan yang disembunyikan, melainkan syarat agar hasil dapat direproduksi
tanpa API key. `docs/07` sudah menjelaskannya.

### 4.3 Perancangan basis data
**Gambar g4-2** (10 tabel). Tabel ringkas: nama tabel, fungsi, jumlah kolom.
Sumber: `db/schema.sql` (dan `migrations/` yang dijaga identik oleh
`tools/db/check_schema_parity.py` — sebutkan bahwa paritas itu diuji otomatis, ini nilai plus).

### 4.4 Modul inti (`po-core`)
Sub-subbab per modul, masing-masing 1 paragraf + 1 contoh masukan→keluaran:

| Modul | Contoh konkret yang bagus ditampilkan |
|---|---|
| `money` | `"Rp 1.250.000,-"` → `1250000`; `"1,250,000.00"` → `1250000`; `"N/A"` → `None` (bukan 0) |
| `date` | `"20 November 2026"`, `"20/11/2026"`, `"20 Nop 2026"` → tanggal yang sama |
| `npwp` | `"01.234.567.8-901.000"` → bentuk baku; 16 digit (NIK) diterima, 14/17 ditolak |
| `normalize` | `"No. PO: PO/2026/00123"` → `PO/2026/00123`; alias satuan `pcs`/`buah` |
| `validate` | delapan aturan V1–V8, satu contoh gagal per aturan |
| `confidence` | skor per field → tiga keputusan: auto-accept / review / reject |

Cara cepat mendapatkan contoh nyata: `cargo test -p po-core` — nama tiap test sudah
berupa kalimat (`parse_rupiah_menerima_format_indonesia`). Sebutkan jumlah test per modul;
angkanya dari `cargo test -p po-core -- --list | wc -l`.

### 4.5 Pipeline ekstraksi
Isi: urutan `queued → ocr → extracting → validating → needs_review/auto_accepted`,
**aturan yang tidak boleh dilanggar**: tidak ada jalur ke `approved` tanpa manusia.
Kutip fungsi `Analysis::status()` (`crates/po-app/src/pipeline.rs`) — 12 baris, mudah dibaca
penguji, dan menjadi bukti klaim human-in-the-loop.

### 4.6 Lapisan web
**Gambar g4-3 … g4-7**. Soroti tiga keputusan:
1. **SSR, bukan SPA** — halaman review adalah formulir; tanpa JavaScript pun tetap berfungsi.
2. **Sesi server-side** (token acak 256-bit, hash SHA-256 di DB, cookie `HttpOnly`).
3. **Otorisasi di handler, bukan hanya di tampilan** — semua halaman internal menolak
   anonim, diuji otomatis (`tests/e2e_web.rs`). Ceritakan bahwa uji inilah yang menemukan
   kebocoran halaman review; jujur soal temuan ini justru menaikkan kredibilitas.

### 4.7 Pengujian perangkat lunak
Tabel ini sudah bisa diisi sekarang:

| Jenis uji | Alat | Cakupan |
|---|---|---|
| Unit & integrasi modul | `cargo test` | 312 atribut test (290 `#[test]` + 22 `#[tokio::test]`) |
| Integrasi web tanpa port | `tests/e2e_web.rs` | login, unggah, ekstraksi, review, approve, RBAC, berkas berbahaya |
| Server sungguhan | `make e2e` / CI `web-e2e` | 17 pemeriksaan curl: cookie, multipart, antrean, API JSON |
| Verifikasi non-Rust | `make verify-all` | dataset 200 dokumen (V1–V8), paritas skema (22 objek / 3 migrasi), 202 PO |
| Kontinu | GitHub Actions `rust-ci` | 6 job (5 wajib + `eval-mock` saat dispatch), 0 anotasi |

Kutip nomor check-run terakhir sebagai bukti dapat diverifikasi penguji.

---

## 3. Kerangka BAB 5 — Hasil dan Pembahasan

> Semua tabel di bawah **dibangkitkan**: `make bab5` → `docs/bab5/bab5-bahan.md`.
> Salin tabelnya, lalu tulis kalimat tafsirnya sendiri.

### 5.1 Persiapan eksperimen
Isi dari `docs/bab5/bab5-bahan.md` bagian *Kondisi lingkungan*: OS, Tesseract tersedia/tidak,
Poppler, versi prompt. **Wajib** menyebut mode provider (mock / sungguhan) — angka dari
provider mock tidak boleh diklaim sebagai hasil model bahasa.

### 5.2 Dataset
200 dokumen sintetis: 88 digital, 52 scan, 44 foto, 16 rusak; **150 normal, 50 mendesak**.
Tabel per kategori + alasan kategori itu penting (kategori menentukan apakah OCR terlibat).
Rujuk `docs/06` §2. Komposisi prioritas disebut terpisah karena angka E7 (recall/precision
deteksi mendesak) hanya bermakna bila jumlah dokumen mendesak dan normal diketahui.
Sebutkan bahwa ground truth dihasilkan dari model data yang sama → bebas galat anotasi,
tetapi juga bebas dari keanehan dokumen nyata (masuk §5.7 keterbatasan).

### 5.3 Hasil E0 — baseline
Tabel dari `docs/bab5/bab5-bahan.md` bagian *Metrik per field*. **Jangan lupa** kalimat
pembatas: F1 tinggi pada PDF digital itu wajar karena teks sudah linear; kesulitan
sesungguhnya ada di kategori scan/foto yang butuh OCR. Tanpa kalimat ini, angka 1,000
akan ditanya balik oleh penguji.

### 5.4 Hasil E1 — kualitas OCR
Butuh Tesseract. Jalankan di laptop (bukan CI):

```bash
make eval-ocr        # CER/WER mentah vs +preprocessing
```

Tabel: CER dan WER per kategori (scan, foto, rusak), dua kondisi (mentah, preprocessing).
**Gambar g5-3.** Bila Tesseract tidak tersedia di mesin Anda, tulis apa adanya: hasil ini
belum diukur, dan itu tercatat sebagai keterbatasan — bukan dikarang.

### 5.5 Hasil E2–E5 — perbandingan
Satu sub-subbab per eksperimen, masing-masing: pertanyaan → tabel → satu paragraf tafsir.

| Kode | Pertanyaan | Perintah | Yang dibandingkan |
|---|---|---|---|
| E2 | prompt v1 vs v2 | `make eval-prompt` | F1, khusus field item |
| E3 | model murah vs mahal | `make eval-model` | F1, token, biaya |
| E4a | sumber teks | `eval compare --texts synthetic,tesseract` | pengaruh OCR |
| E4b | masukan teks vs gambar | `make eval-input` | butuh model vision |
| E5 | validasi aktif vs mati | `make eval-validate` | presisi auto-accept |

Aturan penulisan hasil: **satu variabel per tabel.** Jangan membandingkan prompt v1+model A
dengan prompt v2+model B; hasilnya tidak dapat disimpulkan.
Angka token & biaya ada di manifest (`result.tokens_used`, `result.mean_latency_ms`).

### 5.6 Hasil E6 — kalibrasi ambang keyakinan
`make eval-calibrate` menyapu ambang memakai **fungsi skor yang sama dengan produksi**
(`po_core::confidence::score_document_fields`) — sebutkan ini, karena banyak penelitian
memakai rumus terpisah untuk evaluasi dan produksi.
Tabel: ambang, presisi auto-accept, cakupan (berapa PO yang bisa otomatis), **berapa yang
salah**. **Gambar g5-4.** Tafsir: pilih ambang berdasarkan biaya kesalahan, bukan F1 tertinggi.

### 5.7 Hasil D4 — uji pengguna
Isi `eval/d4/sus.csv` dan `waktu.csv` dari responden nyata, lalu:

```bash
make d4-sus && make d4-waktu && make d4-grafik
```

Tabel: skor SUS per responden + rata-rata (×2,5; ≥85 excellent, ≥70 acceptable),
Wilcoxon waktu manual vs sistem (minimal 5 pasangan). **Gambar g5-5.**
Sebutkan jumlah responden dan latar belakangnya (staf pengadaan / mahasiswa) — ini
menentukan seberapa jauh hasilnya boleh digeneralisasi.

### 5.8 Pembahasan
Empat paragraf yang biasanya diminta:
1. **Field mana yang paling sulit dan mengapa** — ambil dari F1 terendah + `details.csv`
   (kolom `hasil` = `FalsePositive`/`FalseNegative`). Kelompokkan penyebabnya.
2. **Kontribusi validasi** — bandingkan E5; sebutkan temuan kritis yang tertangkap aturan
   aritmatika, bukan oleh model.
3. **Beban kerja manusia** — rata-rata field yang perlu dikoreksi per PO (dari
   `extraction_fields` dengan `confidence` di bawah ambang) sebelum vs sesudah kalibrasi.
4. **Kaitan ke rumusan masalah** — satu paragraf per rumusan, masing-masing menunjuk tabel.

### 5.9 Keterbatasan
Sudah tersusun otomatis di `bab5-bahan.md` (§ Keterbatasan). Jangan dipersingkat: bagian
ini yang paling sering menyelamatkan sidang.

---

## 4. Alur kerja yang disarankan

```bash
# 1. Hasil yang bisa dijalankan tanpa API key (bisa kapan saja, termasuk sekarang)
make eval-mock            # E0 baseline → eval/metrics.csv + manifest
make eval-validate        # E5 (mock, tanpa API key)
make eval-robust          # uji ketahanan berkas (mock, tanpa API key)
# E6b (kalibrasi pada data dirusak) dijalankan CI: `calibrate --fixture --out eval/fixture`

# 2. Susun bahan
make bab5                 # → docs/bab5/bab5-bahan.md + metrics.csv + lampiran gambar

# 3. Hasil yang butuh API key (E2, E3, E4b) dan Tesseract (E1)
make eval-prompt eval-model eval-input eval-ocr
make bab5                 # susun ulang: percobaan baru ikut masuk rekap

# 4. Data pengguna (D4) setelah responden selesai
make d4-sus d4-waktu d4-grafik
```

Setiap kali `make bab5` dijalankan, `docs/bab5/` ditulis ulang — jadi aman mengulang.
Yang **tidak** ditimpa: gambar (`docs/bab5/gambar/`) dan dokumen ini.

---

## 5. Hal yang sering ditanya penguji (siapkan jawabannya)

| Pertanyaan | Jawaban singkat | Bukti |
|---|---|---|
| "Kenapa Rust, bukan Python?" | tipe kuat mencegah kesalahan satuan uang/waktu; satu biner tanpa runtime | `docs/02` § keputusan |
| "Kenapa tidak langsung pakai LLM tanpa OCR?" | E4b menjawab: dua jalur diukur, bukan diasumsikan | manifest E4b |
| "Bagaimana mencegah halusinasi?" | validasi aritmatika + sitasi nilai mentah + tidak ada auto-approve | `po-core/src/validate.rs` |
| "Apa bukti sistemnya jalan?" | 4 job CI hijau + `make e2e` (server + curl) | check-run terakhir |
| "Bagaimana hasilnya bisa dipercaya?" | setiap angka punya `manifest.json` berisi konfigurasi & lingkungan | `docs/bab5/bab5-bahan.md` |
| "Kenapa F1-nya 1,000?" | PDF digital: teks sudah linear. Kesulitan di scan/foto (§5.4) | E0 vs E1 |
