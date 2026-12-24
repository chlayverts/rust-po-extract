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

Repo sudah punya `Dockerfile`, `docker-compose.yml`, `.dockerignore`, dan
`deploy/Caddyfile`. Urutan kerjanya:

```bash
# di VPS (Ubuntu 22.04/24.04, 2 GB RAM)
sudo apt update && sudo apt install -y docker.io docker-compose-plugin caddy
git clone <repo> && cd rust-po-extract
cp .env.example .env         # isi OPENAI_API_KEY bila ingin LLM sungguhan
docker compose up -d --build

# akun admin — kata sandi tidak ditulis ke riwayat shell, dan tidak disimpan di .env
read -rsp "Kata sandi: " PO_PASSWORD && export PO_PASSWORD
docker compose run --rm -e PO_PASSWORD app create-user \
    --email anda@kampus.ac.id --name Administrator --role admin
unset PO_PASSWORD

# pastikan image sehat: Poppler, Tesseract + ind.traineddata, prompt, folder unggahan
docker compose run --rm app doctor
```

### Apa yang dijalankan compose

| Layanan | Isi | Catatan |
|---|---|---|
| `app` | `po-app serve` | port hanya `127.0.0.1:3000`; healthcheck `GET /healthz` |
| `worker` | loop `po-app extract-queue` tiap 10 detik | menunggu `app` sehat; ekstraksi tidak menahan request HTTP |
| `redis` | hitungan percobaan login | **tanpa port**: hanya jaringan compose yang menjangkaunya; `appendonly` agar restart tidak mengembalikan jatah tebak |
| volume `data` | `/data/app.db` + `/data/uploads` | tanpa ini **semua PO hilang setiap redeploy** |

Image produksi berisi biner release, Poppler, dan Tesseract (`ind` + `eng`), berjalan
sebagai user non-root (uid 10001). `db/seed.sql` **tidak** ikut ke image: akun contoh
tidak boleh ada di server publik. Migrasi dijalankan otomatis oleh `serve` saat start;
`docker compose run --rm app migrate` hanya perlu bila Anda ingin menjalankannya sendiri.

### Reverse proxy (TLS)

```bash
sudo cp deploy/Caddyfile /etc/caddy/Caddyfile   # ganti domain di dalamnya
sudo systemctl reload caddy
```

Setelah reload, buktikan `/metrics` memang tertutup dari luar dan tetap terbuka dari server
sendiri — dua jawaban berbeda berarti aturannya bekerja, bukan sekadar ada di berkas:

```bash
curl -s -o /dev/null -w '%{http_code}\n' https://DOMAIN-ANDA/metrics   # 403 dari luar
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:3000/metrics # 200 dari host
```

Caddy menerbitkan sertifikat Let's Encrypt otomatis. Header keamanan tidak perlu
ditambahkan di proxy: aplikasi sudah memasang semuanya pada setiap jawaban.

### Cadangan

```bash
docker run --rm -v po-extract_data:/data:ro -v "$PWD:/backup" alpine \
    tar czf /backup/data.tar.gz -C /data .
```

Perintah itu diuji di workflow `docker-image` (hasilnya harus memuat `app.db`).

### Image di GHCR

Setiap push ke `main` yang lulus seluruh uji asap mempublikasikan image ke
`ghcr.io/<pemilik>/<repo>` dengan dua tag: `latest` dan `sha-<7 digit>`
(`.github/workflows/docker.yml`). Uji asap berjalan **lebih dulu**; image yang gagal
pemeriksaan tidak pernah sampai ke registry. Untuk mengambilnya di VPS:

```bash
docker pull ghcr.io/PEMILIK/REPO:latest
```

**Paket yang didorong dengan `GITHUB_TOKEN` lahir privat.** Selama belum diubah, `docker
pull` di atas gagal dengan `unauthorized` untuk siapa pun selain pemilik repo. Mengubahnya
satu kali di halaman paket: *Package settings → Change visibility → Public*. Setelah itu
buktikan sendiri tanpa kredensial:

```bash
docker logout ghcr.io                    # buang kredensial dulu
docker pull ghcr.io/PEMILIK/REPO:latest  # harus berhasil tanpa login
```

Kalau pull tanpa login itu gagal, dokumen ini sedang berbohong — dan yang perlu diperbaiki
setelannya, bukan dokumennya. Sengaja ditulis begitu: baris `docker pull` tanpa catatan
visibilitas adalah klaim yang benar di kertas dan salah di VPS.

Bila langkah publikasi gagal dengan pesan `denied`/`permission`, penyebabnya hampir selalu
setelan repositori, bukan kode: *Settings → Actions → General → Workflow permissions* harus
**Read and write permissions** agar `GITHUB_TOKEN` berwenang menulis paket. Langkah itu kini
meneruskan galat `docker` dan petunjuk ini sebagai anotasi job — kegagalan yang hanya
terbaca di log membuat pemilik repo menebak-nebak.

### Redis (pembatas login bersama)

Redis di sini **hanya** menyimpan hitungan percobaan login yang berumur 15 menit — bukan
cache halaman, bukan database kedua. Alasannya satu: `LoginLimiter` versi memori berlaku
per proses, sehingga dua replika mendapat jatah dua kali lipat dan restart menghapus
hitungan (penyerang cukup menunggu deploy). Dengan `REDIS_URL` terisi, kedua replika
berbagi hitungan yang sama.

```bash
docker compose exec redis redis-cli PING                 # PONG
docker compose exec redis redis-cli --scan --pattern 'po-extract:login:*' | head
curl -s http://127.0.0.1:3000/metrics | grep pembatas    # mode="redis" 1
```

Yang perlu diketahui tentang pilihan ini, jujur:

- **Tanpa port dan tanpa AUTH.** `redis` tidak menerbitkan port, jadi hanya container di
  jaringan compose yang bisa menjangkaunya. AUTH tidak dipasang karena tanpa TLS ia hanya
  menambah rahasia yang bisa tertinggal di berkas, bukan menambah keamanan dari jaringan
  internal. `tools/ci/cek_docker.py` (C20) menjaga agar port tidak pernah terbuka.
- **`appendonly yes`, memori dibatasi 64 MB** dengan `allkeys-lru`: kunci yang dibuang
  adalah yang paling lama — jatah terbaru (yang paling relevan) bertahan, dan penyerang
  yang membanjiri kunci tidak membuat Redis kehabisan memori.
- **Bila Redis mati, login tidak ikut mati.** Aplikasi jatuh ke catatan memori proses,
  menaikkan `po_login_pembatas_galat_total`, dan menulis `WARN` di log. Perlindungan
  menjadi per-proses lagi, bukan hilang — dan itu terlihat di `/metrics`, bukan hanya di log.
- **Jendela waktu Redis bersifat tetap**, bukan geser seperti versi memori: penyerang yang
  menembak tepat di batas jendela bisa mendapat hingga dua kali batas. Untuk memperlambat
  penebakan kata sandi itu memadai; kalau butuh presisi geser, jendelanya harus diperkecil.
- **`rediss://` (TLS) ditolak** dengan pesan, bukan diam-diam menyambung tanpa enkripsi.
- Kosongkan `REDIS_URL=` untuk kembali ke memori proses (satu container, demo laptop).

### Yang wajib ada di konfigurasi container

| Hal | Nilai | Kenapa |
|---|---|---|
| Volume untuk `/data` | `DATABASE_URL=sqlite:///data/app.db`, `UPLOAD_DIR=/data/uploads` | Tanpa volume, **semua PO hilang setiap redeploy** |
| Health check | `GET /healthz` → 200 | Supaya platform tahu kapan siap |
| Metrik | `GET /metrics` (teks Prometheus) | Isinya hanya hitungan, tetapi **tanpa autentikasi** karena perayap tidak memegang sesi. `deploy/Caddyfile` menutupnya untuk jaringan luar (`@metrik_luar` → `403`), jadi hanya `127.0.0.1`/LAN yang bisa membaca |
| Port | `BIND_ADDR=0.0.0.0:3000` di dalam container, diterbitkan hanya ke `127.0.0.1` | Akses publik harus lewat proxy yang menangani TLS |
| Reverse proxy | Caddy/Nginx + HTTPS, lalu `COOKIE_SECURE=1` | Cookie sesi diberi `Secure` hanya lewat HTTPS |
| Pembatas login | `REDIS_URL=redis://redis:6379` (bawaan compose) | Tanpa ini batas percobaan berlaku per proses: dua replika = dua kali jatah, restart = hitungan nol |
| Worker | `po-app extract-queue` terjadwal, bukan di dalam request | Ekstraksi bisa puluhan detik; menahannya di request membuat browser menggantung |

Semua butir di atas sudah diterapkan di `docker-compose.yml`; tabelnya disimpan karena
inilah yang harus diperiksa bila konfigurasi itu diubah.

---

## 5. Yang wajib diatur sebelum menyentuh internet

Ini bukan teori; semuanya terbaca dari kode sekarang.

1. **Setel `COOKIE_SECURE=1`.** Cookie sesi ditulis `HttpOnly; SameSite=Lax`, dan penanda
   `Secure` ditambahkan **hanya** bila variabel ini bernilai `1` (`secure_flag()` di
   `crates/po-app/src/web/auth_mw.rs`). Tidak dibuat otomatis dengan dua alasan: aplikasi
   tidak dapat mengetahui apakah dirinya di balik TLS, dan pada demo HTTP lokal cookie
   `Secure` dibuang peramban — login akan tampak berhasil lalu langsung logout. Di VPS
   dengan Caddy/Nginx: **setel `COOKIE_SECURE=1`**.
2. **Pembatasan percobaan login sudah ada** — 10 kegagalan per (alamat IP **+ akun**) dalam
   jendela 15 menit, dijawab `429` (`LoginLimiter` di `handlers/auth.rs`), dan diperiksa
   **sebelum** kata sandi diverifikasi. Di `docker-compose.yml` hitungannya disimpan di
   layanan `redis` (`REDIS_URL`), sehingga berlaku antar-replika dan bertahan saat restart;
   tanpa `REDIS_URL` ia kembali ke memori proses. Lihat §4 "Redis (pembatas login bersama)".
   Alamat IP diambil dari `ConnectInfo`, atau dari entri **paling kanan**
   `X-Forwarded-For` bila `TRUST_PROXY=1` (bawaan `docker-compose.yml`). Entri paling kanan
   dipilih karena ditulis oleh proxy kita sendiri; entri di kirinya bisa dikarang klien.
   Karena kuncinya pasangan IP+akun (ditambah agregat per IP dengan batas jauh lebih longgar),
   satu penyerang tidak dapat mengunci rekan satu kantor — masalah yang muncul bila kuncinya
   hanya IP di belakang proxy, ketika semua permintaan tampak berasal dari `127.0.0.1`.
   Jangan setel `TRUST_PROXY=1` bila port 3000 terbuka langsung ke internet.
3. **`db/seed.sql` memuat akun contoh.** Berkas itu sengaja tidak ikut ke image produksi
   (dan `tools/ci/cek_docker.py` menjaga agar tidak ada yang menambahkannya). Akun dibuat
   lewat `create-user`.
4. **Bawaan `docker-compose.yml` sudah aman untuk server publik:** `COOKIE_SECURE=1` dan
   port hanya `127.0.0.1:3000`. Untuk menguji lewat HTTP polos di laptop, setel
   `COOKIE_SECURE=0` — tanpa itu peramban membuang cookie dan login tampak berhasil lalu
   langsung logout.

Header keamanan (`X-Frame-Options: DENY`, CSP, `nosniff`, `Referrer-Policy`) sudah dipasang
aplikasi pada setiap jawaban, jadi reverse proxy tidak perlu menambahkannya lagi.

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

## 7. Cadangan dan pemulihan

Dua skrip, satu alasan: cadangan yang **belum pernah dipulihkan** bukan cadangan.

```bash
sh deploy/backup.sh                                  # → backup/data-<UTC>.tar.gz
TUJUAN=/mnt/luar SIMPAN=14 sh deploy/backup.sh       # ke disk/mount lain, simpan 14
sh deploy/restore.sh backup/data-20261209T023000Z.tar.gz
sh deploy/restore.sh arsip.tar.gz --paksa            # volume sudah berisi data lama
```

**Kenapa bukan `cp /data/app.db`.** Database berjalan dalam mode WAL, jadi commit terakhir
bisa masih berada di `app.db-wal` dan belum masuk ke `app.db`. Salinan berkas utama saja
terbuka normal, tampak sehat, dan tetap kehilangan transaksi terbaru. Karena itu
`backup.sh`: hentikan penulis → salin **seluruh** volume → verifikasi isi arsip → hidupkan
lagi (lewat `trap`, sehingga layanan kembali walau penyalinan gagal).

Jadwal harian (crontab host, bukan di dalam container):

```cron
30 2 * * * cd /srv/po-extract && sh deploy/backup.sh >> /var/log/po-backup.log 2>&1
```

Yang **tetap** perlu Anda pikirkan: arsip itu berada di mesin yang sama dengan datanya.
Disk mati berarti keduanya hilang. Salin `backup/` ke tempat lain (`rsync`, object storage,
atau disk eksternal) — `backup.sh` mengingatkan hal ini di akhir keluarannya, tetapi tidak
melakukannya untuk Anda.

Pemulihan diuji di CI (workflow `docker-image`): buat akun → cadangkan → **hapus volume** →
pulihkan → akun harus ada lagi. Itu sebabnya statusnya di §8 kini ✅, bukan ⬜.

---

## 8. Yang belum dikerjakan (jujur)

| Hal | Status |
|---|---|
| `Dockerfile` multi-stage (Rust build → runtime berisi Tesseract + Poppler) | ✅ ada; dibangun & diuji di workflow `docker-image` |
| `docker-compose.yml` dengan volume `/data` + health check | ✅ ada (`app` + `worker`) |
| Konfigurasi Caddy/Nginx (HTTPS + proxy) | ✅ `deploy/Caddyfile` (divalidasi `caddy validate` di CI) |
| `Secure` pada cookie + rate limit login | ✅ ada (`COOKIE_SECURE=1`, `LoginLimiter`) |
| Jadwal `extract-queue` (cron/timer di container) | ✅ layanan `worker` di compose |
| Lockfile dependensi (`Cargo.lock`) | ✅ ada (302 paket); image dibangun dengan `--locked` |
| Pemeriksa statis berkas despliegue | ✅ `tools/ci/cek_docker.py`, ikut `make verify-all` |
| Pembatas login lintas replika | ✅ dikerjakan: `REDIS_URL` + layanan `redis` di compose; uji `dua_proses_berbagi_hitungan` membuktikan dua instance melihat hitungan yang sama, dan `cek_docker.py` (C19–C23) menjaga agar Redis tidak terbuka ke luar atau kehilangan penyimpanan |
| HSTS (`Strict-Transport-Security`) | ✅ dipasang `deploy/Caddyfile` (max-age 1 tahun, tanpa `includeSubDomains`); aplikasi tidak dapat menambahkannya karena tidak tahu apakah diakses lewat HTTPS |
| Cadangan aman-WAL (`deploy/backup.sh`) + rotasi | ✅ menyalin seluruh volume setelah penulis berhenti; arsip diverifikasi |
| Pemulihan bencana (`deploy/restore.sh`) | ✅ **diuji** di CI: buat akun → cadangkan → hapus volume → pulihkan → akun ada lagi |
| Cadangan disalin ke luar mesin | ⬜ tetap tugas operator (`rsync`/object storage); skrip hanya mengingatkan |
| Job ekstraksi gagal | ✅ dicoba ulang otomatis (30 detik, lalu 2 menit; maks. 3 kegagalan), lalu satu kesempatan per `po-app retry-failed` |

Catatan: butir "belum ada `Dockerfile`" di bagian ini sebelumnya benar untuk keadaan
lama; tabel ini diperbarui setelah berkas-berkas itu dibuat.

---

## 9. Ringkas untuk dijawab saat ditanya penguji

> "Sistem ini satu biner Rust dengan SQLite dan Tesseract, jadi butuh proses server dan
> disk yang persisten. Untuk sidang dijalankan lokal tanpa internet; untuk URL publik
> dipasang di VPS satu container dengan reverse proxy HTTPS. Vercel dan Supabase tidak
> dipakai karena keduanya mengubah arsitektur, bukan sekadar memindahkan aplikasi."
