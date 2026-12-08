# Daftar gambar yang harus diambil

Diurutkan sesuai kemunculan di BAB 4 lalu BAB 5. Simpan dengan nama berkas
di kolom ketiga agar tautan di dokumen tidak perlu diubah.

| Kode | Isi | Berkas | Cara memperoleh |
|---|---|---|---|
| g4-1 | Arsitektur sistem (7 crate + alur data) | `docs/bab5/gambar/bab4/arsitektur.png` | diagram.drawio/draw.io ekspor PNG |
| g4-2 | Skema basis data 10 tabel | `docs/bab5/gambar/bab4/skema-db.png` | dbdiagram.io atau draw.io |
| g4-3 | Halaman login | `docs/bab5/gambar/bab4/web-login.png` | otomatis: job CI `tangkapan-layar` |
| g4-4 | Dasbor (angka + antrean tinjauan) | `docs/bab5/gambar/bab4/web-dasbor.png` | otomatis: job CI `tangkapan-layar` |
| g4-5 | Halaman unggah (jenis & batas berkas) | `docs/bab5/gambar/bab4/web-unggah.png` | otomatis: job CI `tangkapan-layar` |
| g4-6 | Halaman review: nilai mesin vs final + badge keyakinan | `docs/bab5/gambar/bab4/web-review.png` | otomatis: job CI (paling penting) |
| g4-7 | Halaman detail + jejak audit | `docs/bab5/gambar/bab4/web-audit.png` | otomatis: job CI `tangkapan-layar` |
| g4-8 | Antrean ekstraksi di terminal (extract-queue) | `docs/bab5/gambar/bab4/cli-antrean.png` | screenshot terminal |
| g4-9 | Dasbor pada ponsel 390 px (tabel tidak melebarkan halaman) | `docs/bab5/gambar/bab4/web-dasbor-ponsel.png` | otomatis: job CI `tangkapan-layar` |
| g4-10 | Halaman review pada ponsel 390 px | `docs/bab5/gambar/bab4/web-review-ponsel.png` | otomatis: job CI `tangkapan-layar` |
| g5-1 | F1 per field (batang) | `docs/bab5/gambar/bab5/f1-per-field.png` | otomatis: `make bab5-gambar` dari metrics.csv |
| g5-2 | Perbandingan percobaan (batang kelompok) | `docs/bab5/gambar/bab5/perbandingan.png` | otomatis: `make bab5-gambar` (≥2 percobaan) |
| g5-3 | CER/WER OCR mentah vs preprocessing (E1) | `docs/bab5/gambar/bab5/ocr-cer.png` | butuh Tesseract |
| g5-4 | Kurva ambang keyakinan vs presisi auto-accept (E6) | `docs/bab5/gambar/bab5/kalibrasi.png` | dari eval calibrate |
| g5-5 | Skor SUS per responden + garis ambang 70 | `docs/bab5/gambar/bab5/sus.png` | otomatis: `make bab5-gambar` dari eval/d4/sus.csv |

Yang **wajib** ada untuk sidang: g4-6 (halaman review), g5-1, g5-2, g5-5.
Sisanya menambah kelengkapan, bukan syarat.

## Status pengambilan

| Kode | Ada? | Cara |
|---|---|---|
| g4-1 | ⬜ | diagram.drawio/draw.io ekspor PNG |
| g4-2 | ⬜ | dbdiagram.io atau draw.io |
| g4-3 | ✅ | otomatis: job CI `tangkapan-layar` |
| g4-4 | ✅ | otomatis: job CI `tangkapan-layar` |
| g4-5 | ✅ | otomatis: job CI `tangkapan-layar` |
| g4-6 | ✅ | otomatis: job CI (paling penting) |
| g4-7 | ✅ | otomatis: job CI `tangkapan-layar` |
| g4-8 | ⬜ | screenshot terminal |
| g4-9 | ✅ | otomatis: job CI `tangkapan-layar` (viewport 390 px) |
| g4-10 | ✅ | otomatis: job CI `tangkapan-layar` (viewport 390 px) |
| g5-1 | ✅ | otomatis: `make bab5-gambar` dari metrics.csv |
| g5-2 | ⬜ | otomatis: `make bab5-gambar` (≥2 percobaan) |
| g5-3 | ⬜ | butuh Tesseract |
| g5-4 | ⬜ | dari eval calibrate |
| g5-5 | ⬜ | otomatis: `make bab5-gambar` dari eval/d4/sus.csv |

Catatan batas yang harus dinyatakan di teks BAB 4:

1. Panel "Dokumen asli" pada g4-6 tampak kosong karena Chromium headless
   (peramban di CI) tidak punya penampil PDF. Berkasnya sendiri benar: uji e2e
   memastikan `GET /po/:id/document` menjawab 200 berawalan `%PDF`.
2. Dokumen contoh adalah PDF sintetis tanpa font tersemat; teksnya tetap
   terbaca ekstraktor, tetapi bisa tampil sebagai kotak di peramban.
3. OCR/LLM berjalan dalam mode `mock`; angka resmi tetap dari `cargo run -p eval`.
4. Gambar ponsel (g4-9, g4-10) diambil pada viewport 390×844 dengan `is_mobile=true`.
   Skrip **mengukur** `scrollWidth` halaman sebelum memotret dan menulis peringatan ke
   anotasi CI bila halaman melebar; jadi "sudah responsif" pada BAB 4 punya angka, bukan
   hanya klaim. Panel dokumen asli tetap kosong karena alasan butir 1.
