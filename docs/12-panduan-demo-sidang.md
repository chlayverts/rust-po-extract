# 12 — Panduan Demo Sidang (10 menit)

Tujuan dokumen ini: **Anda tidak perlu menghafal perintah.** Satu perintah menyiapkan
semua, sisanya adalah alur cerita yang sudah terbukti berjalan (diuji `make e2e` dan
job CI `web-e2e` pada setiap commit).

---

## 0. Sebelum sidang (H-1, sekali saja)

```bash
make setup-py          # Pillow + reportlab + pypdf (dataset & pratinjau evaluasi)
make dataset           # 200 dokumen sintetis (~15 detik)
make bab5              # opsional: bahan angka BAB 5
```

Lalu uji bahwa demo benar-benar jalan:

```bash
bash tools/demo/sidang.sh --siapkan
```

Bila semua baris bertanda ✔, hari-H tidak perlu menyiapkan apa pun lagi.

> **Cadangan wajib.** Rekam demo ini sekali (OBS/HP) dan simpan `demo-sidang.mp4`.
> Laptop mati, proyektor tidak mendukung, atau port 3000 bentrok — video ini yang
> menyelamatkan. Sebutkan di awal presentasi bahwa video tersedia bila diperlukan.

---

## 1. Hari-H — menit 0–1: menyalakan sistem

```bash
bash tools/demo/sidang.sh
```

Skrip akan: memeriksa biner (membangun bila perlu) → menyiapkan database baru →
membuat akun → mengunggah satu PO contoh lewat formulir → mengekstrak antrean →
mencetak isi database → menyalakan server di `http://localhost:3000`.

Jangan mengetik apa pun setelah ini. Buka peramban: `http://localhost:3000`.

| Hal | Nilai |
|---|---|
| Akun | `admin@pengadaan.local` / `demo-sidang-2026` |
| Mode OCR/LLM | **mock** — sebutkan ini di awal, jangan sampai dikesan disembunyikan |
| Data | 1 PO hasil ekstraksi nyata (lewat pipeline), bukan baris database buatan |

**Kalimat pembuka yang disarankan:**

> "Semua yang saya tunjukkan berjalan tanpa internet. OCR dan model bahasa memakai mode
> mock yang deterministik supaya demo tidak bergantung pada kuota API — hasil sungguhan
> dengan API key ada di BAB 5, tabel dan manifestnya bisa dibuka."

Mengatakan ini di depan lebih baik daripada ditanya belakangan.

---

## 2. Menit 1–3: dasbor & login

1. Halaman login — tunjukkan pesan galat **seragam** ("email atau kata sandi tidak
   cocok"). Jelaskan alasannya: mencegah penyerang mengetahui email mana yang terdaftar.
2. Masuk. Dasbor menampilkan total PO, nilai tercatat, antrean tinjauan.

**Poin yang dikatakan:** angka di dasbor dihitung dari database, bukan konstanta. Bila
Anda menekan F5 setelah approve, angkanya berubah.

---

## 3. Menit 3–5: unggah

1. Buka **Unggah**. Sebutkan tiga batas: jenis berkas (PDF/PNG/JPG), ukuran maksimum,
   dan nama simpan = hash SHA-256 (bukan nama dari pengguna).
2. Unggah `data/synthetic/documents/PO-0002/source.pdf`.
3. Halaman konfirmasi menampilkan **hash** berkas. Jelaskan: duplikat terdeteksi dari
   hash, dan nama berkas dari pengguna tidak pernah dipakai sebagai jalur (mencegah
   `../../etc/passwd`).

**Poin penting:** unggah **tidak** langsung mengekstraksi. Jelaskan alasannya: OCR+LLM
butuh detik sampai puluhan detik; menahannya di dalam request membuat browser menunggu
dan server menahan koneksi. Di sinilah antrean bekerja.

---

## 4. Menit 5–8: review — bagian inti

1. Buka **Daftar PO** → klik PO yang baru diekstraksi → **Tinjau & koreksi**.
2. Tunjukkan tiga hal, berurutan:
   - **Nilai mesin vs nilai final** — selisih di antaranya adalah data penelitian.
   - **Badge keyakinan** hijau/kuning/merah — berasal dari skor pipeline, bukan hiasan UI.
   - **Panel dokumen asli** di kiri — operator tidak perlu mengingat-ingat tampilan PO.
3. Ubah satu field (mis. syarat pembayaran), **Simpan koreksi**.
4. Buka **detail PO** → tunjukkan entri **jejak audit**: nilai lama, nilai baru, siapa,
   kapan.

**Kalimat kunci (ini yang dinilai):**

> "Hasil model tidak pernah langsung masuk database sebagai disetujui. Ada dua penghalang:
> validasi aritmatika V1–V8, lalu manusia. Setiap koreksi tercatat, sehingga jumlah
> koreksi per PO bisa dihitung ulang dari database saat menyusun BAB 5."

5. Klik **Setujui PO**. Status berubah menjadi `approved`.

---

## 5. Menit 8–9: bukti teknis (bila penguji minta)

Tiga hal yang bisa dibuka cepat — siapkan di tab terpisah **sebelum** sidang:

| Tab | Isi | Untuk menjawab |
|---|---|---|
| `https://github.com/…/actions` | 5 job hijau, 0 anotasi | "apakah benar jalan?" |
| `docs/bab5/bab5-bahan.md` | tabel metrik + kondisi lingkungan | "angkanya dari mana?" |
| `eval/experiments/*/manifest.json` | konfigurasi + versi prompt + OS | "bisa direproduksi?" |

Bila ditanya "kenapa F1-nya 1,000 di laporan pratinjau": jawab bahwa itu **baseline
heuristik pada PDF digital** — teksnya sudah linear, jadi membaca ulang hanyalah
pekerjaan pola. Kesulitan sesungguhnya ada di 30 dokumen scan/foto yang butuh OCR, dan
itu diukur terpisah (E1).

---

## 6. Menit 9–10: penutup

Tiga kalimat yang menyimpulkan:

1. **Yang dibangun:** sistem pengadaan berbasis web yang menerima PO dalam bentuk
   PDF/scan/foto, mengekstraksi field-nya dengan OCR + LLM, lalu menyerahkannya ke
   operator untuk ditinjau.
2. **Yang diukur:** akurasi per field (F1), kualitas OCR (CER/WER), pengaruh prompt &
   model, dan beban koreksi manusia — semuanya dapat dilacak ke berkas manifest.
3. **Yang belum:** uji pengguna masih kecil, dokumen sintetis, dan satu pengguna konkuren.
   Ini batas yang dinyatakan, bukan disembunyikan.

---

## 7. Bila ada yang gagal di tengah demo

| Gejala | Tindakan cepat |
|---|---|
| Port 3000 dipakai | `BIND_ADDR=0.0.0.0:3001 bash tools/demo/sidang.sh` |
| Halaman kosong / data aneh | `bash tools/demo/sidang.sh --bersihkan` lalu jalankan lagi |
| Login ditolak | hapus database (`--bersihkan`) — akun lama mungkin berbeda kata sandi |
| Server tidak mau hidup | putar `demo-sidang.mp4`, lanjutkan presentasi |
| Ditanya angka yang tidak ada di tabel | "belum diukur, tercatat sebagai keterbatasan di BAB 5" — jawaban ini sah |

**Yang tidak boleh dilakukan:** mengarang angka, atau mengaku demo memakai model
sungguhan padahal mock. Satu ketahuan, seluruh kredibilitas hilang.

---

## 8. Daftar periksa 5 menit sebelum masuk ruang

- [ ] `bash tools/demo/sidang.sh --siapkan` → semua ✔
- [ ] Peramban dibuka di `http://localhost:3000`, sudah login
- [ ] Tab GitHub Actions & `docs/bab5/bab5-bahan.md` sudah terbuka
- [ ] `demo-sidang.mp4` ada di desktop
- [ ] Laptop tidak sleep, charger tersambung, notifikasi dimatikan

---

## 9. Uji coba terbatas (pilot) — berbeda dari demo sidang

Demo memakai OCR/LLM `mock` dan satu akun. **Uji coba** berarti pengguna nyata memasukkan
PO nyata, jadi tiga hal berikut wajib diperiksa lebih dulu.

### 9.1 Prasyarat teknis

```bash
# 1. Database aplikasi dibangun lewat migrasi (bukan `make db` dari skema)
make db-reset && make migrate          # hapus lalu bangun ulang; aman untuk DB baru
po-app check                           # pastikan semua tabel ada

# 2. Alat OCR nyata
tesseract --version && pdftotext -v    # keduanya harus ada (Poppler untuk PDF)
# .env: OCR_ENGINE=tesseract  TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata
po-app doctor                          # semua baris harus ✔ (exit 0)

# 3. Provider LLM nyata
# .env: LLM_PROVIDER=openai  LLM_MODEL=gpt-4o-mini  OPENAI_API_KEY=sk-...
po-app extract <satu-berkas-uji>.pdf --json   # sekali, sebelum pengguna masuk
```

### 9.2 Konfigurasi yang mudah terlupa

| Setelan | Nilai untuk uji coba | Bila salah |
|---|---|---|
| `COOKIE_SECURE` | `1` bila dilayani lewat HTTPS | cookie `Secure` di HTTP polos ditolak peramban → login tampak berhasil lalu logout |
| `TRUST_PROXY` | `1` **hanya** bila di belakang Caddy/Nginx milik sendiri | bila port 3000 terbuka langsung: header `X-Forwarded-For` dapat dikarang, pembatas login tidak berarti |
| `BIND_ADDR` | `127.0.0.1:3000` bila ada proxy | tanpa proxy, port terbuka menganggur di jaringan |
| Akun | `po-app create-user` (jangan pakai akun contoh `db/seed.sql`) | kata sandi contoh tidak dapat dipakai masuk, tetapi akunnya tetap ada |
| `UPLOAD_DIR` | folder yang di-*backup* | unggahan hilang saat pembersihan |

### 9.3 Batas yang harus disampaikan ke pengguna uji coba

Ini bukan daftar "belum selesai", melainkan batas yang sudah diketahui dan diuji:

- **Keputusan akhir hanya oleh manusia.** Tidak ada jalur otomatis ke status `approved`;
  PO yang skornya tinggi tetap masuk antrean tinjauan (`auto_accepted` hanya menandai
  keyakinan mesin).
- **Ekstraksi berjalan dari antrean**, bukan di dalam request unggah. Setelah mengunggah,
  jalankan `make queue` (atau worker `extract-queue`); tanpa itu dokumen tetap `queued`.
- **Pembatas login disimpan di memori proses** — satu container aman; banyak replika
  memerlukan penyimpanan bersama.
- **CSRF dijaga lewat `Origin`/`Referer`/`Sec-Fetch-Site`**, bukan token per-formulir.
  Klien non-peramban (curl/API) yang mengirim cookie sesi tidak terkena pemeriksaan ini.
- **Belum ada antivirus** pada unggahan: validasi hanya ekstensi + tanda tangan isi berkas.
- **`chrono` berstatus *unmaintained* di RUSTSEC** (bukan kerentanan); pengecualiannya
  tercatat di `audit.toml` beserta rencana migrasi.
- **Belum ada rate limit umum** di lapisan web (hanya login). Jangan buka ke internet tanpa
  proxy yang membatasi.

### 9.4 Yang harus disiapkan sebelum hari pertama

1. **Backup** `db/app.db` + `UPLOAD_DIR` (SQLite: salin berkasnya saat server berhenti,
   atau `.backup`).
2. Satu akun per peran: `staf` (boleh mengoreksi & memutuskan) dan `pimpinan`
   (hanya melihat) — RBAC sudah diuji e2e.
3. Satu berkas PO uji yang sudah diekstrak lebih dulu, sebagai pembanding bila hasil
   pengguna pertama terasa aneh.
4. Tempat mencatat temuan: nomor PO, jam, dan apa yang diharapkan vs yang muncul — ini
   bahan BAB 5/6 dan dasar perbaikan berikutnya.
