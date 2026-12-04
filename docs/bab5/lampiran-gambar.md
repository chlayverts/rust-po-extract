# Daftar gambar yang harus diambil

Diurutkan sesuai kemunculan di BAB 4 lalu BAB 5. Simpan dengan nama berkas
di kolom ketiga agar tautan di dokumen tidak perlu diubah.

| Kode | Isi | Berkas | Cara memperoleh |
|---|---|---|---|
| g4-1 | Arsitektur sistem (7 crate + alur data) | `docs/bab5/gambar/bab4/arsitektur.png` | diagram.drawio/draw.io ekspor PNG |
| g4-2 | Skema basis data 8 tabel | `docs/bab5/gambar/bab4/skema-db.png` | dbdiagram.io atau draw.io |
| g4-3 | Halaman login | `docs/bab5/gambar/bab4/web-login.png` | make serve → /login |
| g4-4 | Dasbor (angka + antrean tinjauan) | `docs/bab5/gambar/bab4/web-dasbor.png` | setelah seed-synthetic |
| g4-5 | Halaman unggah + konfirmasi hash SHA-256 | `docs/bab5/gambar/bab4/web-unggah.png` | POST /upload |
| g4-6 | Halaman review: nilai mesin vs final + badge keyakinan | `docs/bab5/gambar/bab4/web-review.png` | paling penting |
| g4-7 | Halaman detail + jejak audit | `docs/bab5/gambar/bab4/web-audit.png` | setelah 1 koreksi |
| g4-8 | Antrean ekstraksi di terminal (extract-queue) | `docs/bab5/gambar/bab4/cli-antrean.png` | screenshot terminal |
| g5-1 | F1 per field (batang) | `docs/bab5/gambar/bab5/f1-per-field.png` | dibuat dari metrics.csv |
| g5-2 | Perbandingan percobaan (batang kelompok) | `docs/bab5/gambar/bab5/perbandingan.png` | dari rekap percobaan |
| g5-3 | CER/WER OCR mentah vs preprocessing (E1) | `docs/bab5/gambar/bab5/ocr-cer.png` | butuh Tesseract |
| g5-4 | Kurva ambang keyakinan vs presisi auto-accept (E6) | `docs/bab5/gambar/bab5/kalibrasi.png` | dari eval calibrate |
| g5-5 | Skor SUS per responden + garis ambang 70 | `docs/bab5/gambar/bab5/sus.png` | dari eval/d4/sus.csv |

Yang **wajib** ada untuk sidang: g4-6 (halaman review), g5-1, g5-2, g5-5.
Sisanya menambah kelengkapan, bukan syarat.
