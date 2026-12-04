# 14 — Deploy: ke mana aplikasi ini cocok (dan ke mana tidak)

Jawaban singkat: **satu container Linux di VPS murah**, bukan Vercel, bukan Netlify, bukan
Supabase sebagai backend. Dokumen ini menjelaskan alasannya dengan bukti dari kode, lalu
memberi dua jalur praktis: (A) demo di laptop, (B) online di VPS dengan Docker.

---

## 1. Apa yang sebenarnya dibutuhkan aplikasi ini

| Kebutuhan | Bukti di repo |
|---|---|
| Proses server yang hidup terus (Axum) | `crates/po-app/src/main.rs` → `serve`; sesi disimpan di SQLite, bukan di cookie |
| **Filesystem yang persisten** | `UPLOAD_DIR` menampung PDF asli; `DATABASE_URL` default `sqlite://db/app.db` |
| Biner native + pustaka sistem | Tesseract (`ind.traineddata`), Poppler (`pdftotext`, `pdftoppm`) |
| RAM & CPU yang tidak tidur | OCR + render PDF; bukan pekerjaan milidetik |
| Satu port HTTP | `BIND_ADDR`, default `0.0.0.0:3000`; `/healthz` untuk health check |
| Kunci rahasia di sisi server | `OPENAI_API_KEY` dibaca `po-llm`, tidak pernah ke browser |

Empat hal pertama itu **tidak bisa** dipenuhi platform serverless (Vercel/Netlify/Cloudflare
Workers): filesystem-nya sementara, durasi fungsi dibatasi, dan mengemas Tesseract + Poppler
ke dalam fungsi adalah perjuangan yang tidak sepadan untuk skripsi.

---

## 2. Peringkat pilihan

| Peringkat | Tempat | Cocok untuk | Catatan |
|---|---|---|---|
| **1** | **Laptop sendiri** | demo sidang (wajib) | Sudah disiapkan `make demo`. Tanpa internet, tanpa biaya, tanpa risiko jaringan kampus. |
| **2** | **VPS 1–2 GB + Docker** (Hetzner, DigitalOcean, Contabo, IDCloudHost) | URL publik untuk pembimbing/penguji | ± Rp 50–100 ribu/bulan. Ini yang dirujuk `docs/02` §6. |
| **3** | **Fly.io / Railway / Render** (container) | URL publik tanpa mengurus server | Perlu **volume** untuk SQLite + unggahan, dan Dockerfile. Catatan: akun gratis sering tidur — OCR pertama terasa lambat. |
| 4 | Sekolah/kampus (server lab) | bila diizinkan | Sering tanpa akses `sudo` untuk Tesseract → pakai `OCR_ENGINE=mock`. |
| ❌ | **Vercel / Netlify / Cloudflare Workers** | hanya halaman profil statis | Serverless: tanpa disk persisten, tanpa proses panjang, Tesseract tidak realistis. |
| ❌ | **Supabase** sebagai backend | tidak dipakai | Aplikasi memakai SQLite tertanam. Mengganti ke Postgres = menulis ulang lapisan `po-db` — bukan pekerjaan deploy, melainkan pekerjaan skripsi baru. |
| ❌ | **Figma** | tidak relevan | Alat desain. Berguna nanti untuk gambar g4-1/g4-2 (diagram arsitektur & skema), bukan untuk menjalankan sistem. |

Bila pembimbing meminta "link yang bisa dibuka", jalur 2 atau 3 sudah cukup; jangan
memaksakan Vercel lalu menghabiskan dua hari pada hal yang bukan kontribusi skripsi.

---

## 3. Jalur A — demo di laptop (yang dinilai saat sidang)

```bash
make demo          # menyiapkan DB + akun + 1 PO hasil ekstraksi, lalu menyalakan server
# buka http://localhost:3000  ·  admin@pengadaan.local / demo-sidang-2026
```

Rincian alur presentasi ada di `docs/12`. Ini **wajib** tetap jalan walau nanti ada versi
online: jaringan kampus tidak bisa diandalkan saat sidang.

---

## 4. Jalur B — VPS + Docker

Saat ini repo **belum punya `Dockerfile`** (dicatat sebagai pekerjaan, lihat §7). Urutan
kerjanya:

```bash
# di VPS (Ubuntu 22.04, 2 GB RAM)
sudo apt update && sudo apt install -y docker.io docker-compose-plugin
git clone <repo> && cd rust-po-extract
cp .env.example .env         # isi OPENAI_API_KEY bila ingin LLM sungguhan
docker compose up -d --build
```

Yang wajib ada di konfigurasi container:

| Hal | Nilai | Kenapa |
|---|---|---|
| Volume untuk `/data` | `DATABASE_URL=sqlite:///data/app.db`, `UPLOAD_DIR=/data/uploads` | Tanpa volume, **semua PO hilang setiap redeploy** |
| Health check | `GET /healthz` → 200 | Supaya platform tahu kapan siap |
| Port | `BIND_ADDR=0.0.0.0:3000` | Default sudah benar |
| Reverse proxy | Caddy/Nginx + HTTPS | Cookie sesi sebaiknya hanya lewat HTTPS |
| Worker | `po-app extract-queue` terjadwal (cron/timer), bukan di dalam request | Ekstraksi bisa puluhan detik; menahannya di request membuat browser menggantung |

Migrasi & seed dijalankan sekali sebagai perintah, bukan otomatis di image:

```bash
docker compose run --rm app po-app migrate
docker compose run --rm app po-app create-user --email anda@kampus.ac.id --role admin
```

---

## 5. Tiga hal yang harus diperbaiki sebelum menyentuh internet

Ini bukan teori; semuanya terbaca dari kode sekarang.

1. **Cookie sesi belum `Secure`.** `crates/po-app/src/web/auth_mw.rs:101` menulis
   `HttpOnly; SameSite=Lax` tanpa `Secure`. Di HTTPS itu artinya cookie masih bisa ikut
   terkirim pada permintaan HTTP. Tambahkan `Secure` bila `BIND_ADDR` di balik proxy HTTPS.
2. **Belum ada pembatasan percobaan login.** Belum ada rate limit di `/login`. Untuk demo
   tertutup risikonya kecil; untuk URL publik, tambahkan pembatasan sederhana per IP.
3. **`db/seed.sql` memuat akun contoh.** Jangan pasang seed di server publik, atau ganti
   kata sandinya sebelum dibuka. Akun dibuat lewat `create-user`.

Tambahan kecil: `po-app` tidak menangani TLS sendiri (tidak ada `rustls` di `po-app`) —
itu memang tugas reverse proxy. Jangan buka port 3000 langsung ke internet tanpa proxy.

---

## 6. Biaya realistis

| Item | Perkiraan |
|---|---|
| VPS 1–2 GB | Rp 50–100 ribu/bulan (bisa dihentikan setelah sidang) |
| LLM (gpt-4o-mini kelas) | Rp 50–500 per dokumen; seluruh eksperimen ± Rp 100–300 ribu |
| Domain (opsional) | Rp 150 ribu/tahun; subdomain penyedia cukup |
| Tesseract, Poppler, SQLite, Rust | gratis |

Bila hanya butuh URL untuk pembimbing selama sebulan, VPS termurah + `OCR_ENGINE=mock`
sudah cukup dan biayanya di bawah Rp 100 ribu.

---

## 7. Yang belum dikerjakan (jujur)

| Hal | Status |
|---|---|
| `Dockerfile` multi-stage (Rust build → runtime berisi Tesseract + Poppler) | ⬜ belum ada |
| `docker-compose.yml` dengan volume `/data` + health check | ⬜ belum ada |
| Konfigurasi Caddy/Nginx (HTTPS + proxy) | ⬜ belum ada |
| `Secure` pada cookie + rate limit login | ⬜ belum ada |
| Jadwal `extract-queue` (cron/timer di container) | ⬜ belum ada |

Empat yang pertama bisa dikerjakan dalam satu sesi kerja; ukurannya kecil dan tidak
menyentuh logika penelitian, sehingga aman dilakukan setelah angka BAB 5 beres.

---

## 8. Ringkas untuk dijawab saat ditanya penguji

> "Sistem ini satu biner Rust dengan SQLite dan Tesseract, jadi butuh proses server dan
> disk yang persisten. Untuk sidang dijalankan lokal tanpa internet; untuk URL publik
> dipasang di VPS satu container dengan reverse proxy HTTPS. Vercel dan Supabase tidak
> dipakai karena keduanya mengubah arsitektur, bukan sekadar memindahkan aplikasi."
