# 00 — Mulai cepat (Linux, macOS, Windows)

Tujuan: dari clone kosong sampai halaman login terbuka, **satu jalur per sistem operasi**,
tanpa menebak perintah mana yang berlaku di mesin Anda.

Kalau Anda hanya butuh **demo sidang** (OCR & LLM `mock`, tanpa internet), lompat ke
[§7](#7-dua-mode-kerja-mock-untuk-demo-nyata-untuk-pakai) — tapi prasyarat Rust tetap sama.

---

## 1. Pilih jalur Anda

| OS | Jalur yang disarankan | Perkiraan waktu | Bukti uji |
|---|---|---|---|
| **Linux** (Ubuntu/Debian) | Native, ikuti [§4](#4-linux-ubuntu--debian-fedora-arch) | 15–25 menit (build pertama 3–6 menit) | ✅ **diuji di CI setiap commit** (`ubuntu-latest`) |
| **macOS** (Apple Silicon / Intel) | Native via Homebrew, [§5](#5-macos) | 20–30 menit | ⚠️ belum dijalankan di CI; langkah disusun dari dependensi repo |
| **Windows** | **WSL2 (Ubuntu)** → ikuti §4; alternatif **Docker Desktop** [§6](#6-windows-tiga-pilihan) | 20–40 menit | ⚠️ WSL2 = Linux (sama seperti CI), Docker = image yang diuji CI; **PowerShell native** baru sebagian |

Yang **tidak** bisa dihindari di OS mana pun:

| Kebutuhan | Dipakai untuk | Tanpa ini |
|---|---|---|
| Rust (stable, lewat `rustup`) | membangun `po-app`, `eval` | tidak ada biner sama sekali |
| **Poppler** (`pdftotext`, `pdftoppm`) | PDF digital & scan | semua PO ber-PDF gagal di tahap ingest |
| **Tesseract** + `ind.traineddata` | OCR sungguhan (`OCR_ENGINE=tesseract`) | hanya mode `mock` yang jalan |
| Python 3.10+ | `make dataset`, `make verify-all` | dataset sintetis tidak terbentuk |
| `bash` + `make` | `tools/*.sh`, Makefile | perintah harus diketik manual (§2) |

---

## 2. Peta perintah: `make` ↔ perintah mentah

Semua target `make` hanya pembungkus. Kalau `make` tidak ada (Windows PowerShell), pakai
kolom kanan.

| Tujuan | `make` | Perintah mentah |
|---|---|---|
| Siapkan `.env` + folder unggahan | `make setup` | `cp .env.example .env` (PowerShell: `Copy-Item .env.example .env`) lalu `mkdir -p data/uploads` |
| Dependensi Python | `make setup-py` | `python3 -m pip install -r tools/requirements.txt` |
| Dataset 200 dokumen | `make dataset` | `python3 tools/dataset/build.py` |
| Bangun biner | `make build` | `cargo build --workspace` |
| Migrasi database | `make migrate` | `cargo run -p po-app -- migrate` |
| Isi data contoh | `make seed` / `make seed-synthetic` | `cargo run -p po-app -- seed` / `-- seed-synthetic` |
| Periksa lingkungan | `make doctor` | `cargo run -p po-app -- doctor` |
| Buat akun | `make user` | `PO_PASSWORD='...' cargo run -p po-app -- create-user --email admin@pengadaan.local --name Administrator --role admin` |
| Periksa akun / setel ulang sandi | — | `cargo run -p po-app -- users` · `PO_PASSWORD='...' cargo run -p po-app -- reset-password --email admin@pengadaan.local` |
| Nyalakan server | `make serve` | `cargo run -p po-app -- serve` |
| Ekstrak antrean unggahan | `make queue` | `cargo run -p po-app -- extract-queue` |
| Demo sidang (mock) | `make demo` | `bash tools/demo/sidang.sh` |
| Verifikasi tanpa Rust | `make verify-all` | `python3 tools/dataset/verify.py` lalu `python3 tools/db/init_sqlite.py --verify-only` |

---

> **Penting — `.env` tidak dibaca otomatis.** `po-app` membaca **environment**, bukan berkas
> `.env`; hanya `docker compose` yang memuat `.env` sendiri. Jadi setelah mengedit `.env`,
> muat dulu sebelum menjalankan perintah native:
>
> ```bash
> set -a; source .env; set +a          # bash/zsh: semua isi .env menjadi environment
> ```
>
> ```powershell
> Get-Content .env | Where-Object { $_ -match '^\s*[^#]' } | ForEach-Object {
>   $k, $v = $_ -split '=', 2; Set-Item -Path "env:$($k.Trim())" -Value $v.Trim()
> }
> ```
>
> Tanpa langkah ini, mengubah `OCR_ENGINE=tesseract` atau menambahkan `OPENAI_API_KEY` di `.env`
> **tidak berpengaruh** — server tetap memakai `mock` dan Anda akan mengira OCR-nya rusak.

## 3. Langkah bersama (urutan ini, di OS apa pun)

```bash
# 1. Ambil kode
git clone https://github.com/chlayverts/rust-po-extract.git
cd rust-po-extract

# 2. Siapkan .env dan folder unggahan
make setup              # membuat .env dari .env.example (tidak menimpa yang sudah ada)

# 3. Dependensi Python (dataset + verifikasi)
make setup-py
#    Bila ditolak PEP 668 ("externally managed environment"):
#    make setup-venv && source .venv/bin/activate

# 4. Dataset sintetis 200 dokumen (±45 detik)
make dataset            # keluaran: data/synthetic/{documents/,manifest.json,seed.sql}

# 5. Bangun biner (build pertama 3–6 menit)
cargo build --workspace

# 6. Database lewat MIGRASI (bukan skema)
make db-reset           # hanya bila db/app.db pernah dibuat `make db`
make migrate            # membuat db/app.db + tabel _sqlx_migrations
cargo run -p po-app -- check       # ringkasan tabel

# 7. Akun nyata (akun di db/seed.sql kata sandinya placeholder — tidak bisa dipakai masuk)
PO_PASSWORD='GantiIni123!' make user

# 8. Nyalakan
make serve              # http://localhost:3000
```

Buka `http://localhost:3000`, login dengan `admin@pengadaan.local` dan kata sandi pada langkah 7.

> **Kenapa langkah 6 memakai `make migrate`, bukan `make db`?** `make db` membangun database
> dari `db/schema.sql` untuk *verifikasi* (tanpa mencatat `_sqlx_migrations`). Aplikasi
> memakai jalur migrasi Rust; menjalankan `serve` di atas database hasil `make db` berhenti
> dengan pesan yang menyuruh `make db-reset`. Rinciannya di `docs/07` §4b.

### Periksa bahwa semuanya benar

```bash
cargo run -p po-app -- doctor    # semua baris OK → exit 0
curl -fsS http://localhost:3000/healthz && echo
```

`doctor` memeriksa: `pdftotext` (Poppler), `tesseract`, `ind.traineddata`, kunci API LLM sesuai
`LLM_PROVIDER`, dan keterjangkauan database — masing-masing dengan saran perbaikan bila gagal.

---

## 4. Linux (Ubuntu / Debian, Fedora, Arch)

### 4a. Ubuntu 22.04+ / Debian 12+

```bash
sudo apt update
sudo apt install -y build-essential pkg-config clang libssl-dev \
    tesseract-ocr tesseract-ocr-ind libtesseract-dev libleptonica-dev \
    poppler-utils python3 python3-pip python3-venv make git

# Rust (tidak lewat apt — versi apt terlalu tua)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustc --version && cargo --version

# opsional — aplikasi TIDAK memerlukannya (migrasi dijalankan biner `po-app`)
cargo install sqlx-cli --no-default-features --features sqlite
```

Lalu lanjut ke [§3](#3-langkah-bersama-urutan-ini-di-os-apa-pun), dengan **satu penyesuaian**
di `.env` untuk OCR sungguhan:

```dotenv
OCR_ENGINE=tesseract
TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata    # cek: ls -d /usr/share/tesseract-ocr/*/tessdata
```

Binary perlu dibangun dengan fitur OCR: `cargo build -p po-app --features tesseract`.
Tanpa fitur itu, `OCR_ENGINE=tesseract` menolak start dengan pesan yang jelas dan Anda hanya
bisa memakai `OCR_ENGINE=mock`.

### 4b. Fedora

```bash
sudo dnf install -y gcc gcc-c++ make pkgconf-pkg-config clang openssl-devel \
    tesseract tesseract-langpack-ind tesseract-devel leptonica-devel \
    poppler-utils python3 python3-pip git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && source "$HOME/.cargo/env"
```

`TESSDATA_PREFIX=/usr/share/tesseract/tessdata` (periksa dengan `rpm -ql tesseract-langpack-ind | head`).

### 4c. Arch / Manjaro

```bash
sudo pacman -S --needed base-devel clang openssl pkgconf tesseract tesseract-data-ind \
    leptonica poppler python python-pip git
# Rust: sudo pacman -S rustup && rustup default stable
```

`TESSDATA_PREFIX=/usr/share/tessdata`.

---

## 5. macOS

```bash
# 1. Alat dasar Apple (clang, make) — sekali saja
xcode-select --install

# 2. Homebrew (bila belum ada): https://brew.sh
brew install pkg-config tesseract tesseract-lang leptonica poppler python@3.12 git

# 3. Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

`TESSDATA_PREFIX` di macOS **bukan** `/usr/share/...` seperti di Linux — Homebrew menaruhnya di
prefix-nya sendiri:

```bash
brew --prefix                     # Apple Silicon: /opt/homebrew · Intel: /usr/local
ls "$(brew --prefix)/share/tessdata" | grep -E '^(ind|eng)\.'   # harus ada ind.traineddata
```

Isi `.env`:

```dotenv
OCR_ENGINE=tesseract
TESSDATA_PREFIX=/opt/homebrew/share/tessdata     # ganti hasil `brew --prefix` (Intel: /usr/local/share/tessdata)
```

Poppler di macOS berada di `$(brew --prefix)/bin` dan sudah ada di `PATH` — `doctor` akan
menandainya OK.

Catatan `make`: macOS membawa BSD `make` (dari Xcode CLT). Makefile ini ditulis untuk **GNU
make**; bila `make` menolak sintaksnya, `brew install make` lalu pakai `gmake` sebagai ganti
`make`, atau langsung pakai perintah mentah di [§2](#2-peta-perintah-make--perintah-mentah)
(selalu tersedia).

Setelah itu lanjut [§3](#3-langkah-bersama-urutan-ini-di-os-apa-pun).

Catatan Apple Silicon: `cargo build` pertama mengunduh target `aarch64-apple-darwin` — normal,
tidak perlu konfigurasi tambahan.

---

## 6. Windows: tiga pilihan

### 6a. WSL2 (paling sedikit kejutan — **disarankan**)

```powershell
wsl --install -d Ubuntu        # PowerShell sebagai Administrator, lalu restart
```

Di dalam Ubuntu WSL, kerjakan **persis** [§4a](#4a-ubuntu-2204--debian-12): perintah `apt`,
`rustup`, `make`, dan `bash tools/demo/sidang.sh` berjalan apa adanya.

Dua jebakan yang sering terjadi:

- **Simpan repo di `~/` WSL**, bukan di `/mnt/c/...`. `/mnt/c` sangat lambat untuk `cargo build`
  (bisa 5–10× lebih lama) dan izin berkasnya sering bermasalah.
- **Jangan mencampur dua toolchain.** Kalau Rust juga dipasang di Windows, `cargo` yang dipanggil
  di WSL harus yang dari `~/.cargo/bin` (`which cargo` → `/home/.../.cargo/bin/cargo`).

### 6b. Docker Desktop (tanpa memasang Rust/Tesseract)

Cocok kalau Anda ingin melihat sistem berjalan tanpa menyentuh toolchain. Image-nya sudah
memuat Tesseract + `ind.traineddata` + Poppler.

```powershell
Copy-Item .env.example .env
# edit .env: COOKIE_SECURE=0  (kita memakai http://localhost:3000, bukan HTTPS)
docker compose build
docker compose up -d
docker compose exec app po-app create-user --email admin@pengadaan.local --name Administrator --role admin --password "GantiIni123!"
```

Migrasi dijalankan otomatis oleh `po-app serve` saat container start; `docker compose ps`
harus menunjukkan status `healthy`. Buka `http://localhost:3000`.

> Jangan setel `TRUST_PROXY=1` di sini. Compose memang memakai `127.0.0.1:3000` dan itu aman,
> tetapi kalau nanti Anda meneruskan port ke jaringan, `X-Forwarded-For` menjadi bisa dikarang.
> Rincian: `docs/14` dan `SECURITY.md`.

### 6c. PowerShell native (hanya sebagian)

Yang berjalan: `cargo`, `python`, migrasi, server, ekstraksi lewat CLI.
Yang **tidak** berjalan tanpa bantuan: seluruh target `make` dan `tools/*.sh` (butuh `bash`;
pasang **Git for Windows** bila ingin `bash tools/demo/sidang.sh`).

```powershell
# 1. Visual Studio Build Tools + "Desktop development with C++" (untuk linker MSVC)
winget install Microsoft.VisualStudio.2022.BuildTools
# 2. Rust (atau unduh rustup-init.exe dari https://rustup.rs)
winget install Rustlang.Rustup
# 3. Tesseract (installer UB Mannheim) — pilih bahasa Indonesian saat instalasi,
#    atau unduh ind.traineddata ke folder tessdata
# 4. Poppler
scoop install poppler
# 5. Python 3.12
winget install Python.Python.3.12
```

`.env` untuk Windows (pakai **garis miring**, bukan `\`):

```dotenv
DATABASE_URL=sqlite://db/app.db
UPLOAD_DIR=./data/uploads
OCR_ENGINE=tesseract
TESSDATA_PREFIX=C:/Program Files/Tesseract-OCR/tessdata
LLM_PROVIDER=mock
COOKIE_SECURE=
TRUST_PROXY=
```

```powershell
python -m pip install -r tools/requirements.txt
python tools\dataset\build.py
cargo build -p po-app --features tesseract      # butuh clang dari Build Tools
cargo run -p po-app -- migrate
$env:PO_PASSWORD="GantiIni123!"
cargo run -p po-app -- create-user --email admin@pengadaan.local --name Administrator --role admin
cargo run -p po-app -- serve
```

Bila build fitur `tesseract` gagal karena jalur berspasi, instal Tesseract ke `C:\tesseract`
lalu setel `TESSDATA_PREFIX=C:/tesseract/tessdata`. Kalau tetap gagal, jalankan dengan
`OCR_ENGINE=mock` (tanpa `--features tesseract`) — cukup untuk mencoba alur web.

---

## 7. Dua mode kerja: `mock` untuk demo, nyata untuk pakai

| | Mode demo (offline) | Mode nyata |
|---|---|---|
| OCR | `OCR_ENGINE=mock` (tanpa Tesseract, tanpa fitur `tesseract`) | `OCR_ENGINE=tesseract` + build `--features tesseract` |
| LLM | `LLM_PROVIDER=mock` | `LLM_PROVIDER=openai\|gemini\|groq` + `OPENAI_API_KEY=...` |
| Perintah | `bash tools/demo/sidang.sh` (Linux/macOS/WSL) atau `make demo` | `make serve` + `make queue` |
| Akun | `admin@pengadaan.local` / `${PO_PASSWORD:-demo-sidang-2026}` | dibuat sendiri lewat `create-user` |
| Data | `demo/demo.db` (terpisah, selalu dibangun lewat migrasi) | `db/app.db` |

**Jangan tertukar:** `make demo` memakai database sendiri (`demo/demo.db`) sehingga aman
dijalankan berulang kali tanpa merusak data kerja Anda.

---

## 8. Verifikasi

| Perintah | Yang dibuktikan | Butuh Rust? |
|---|---|---|
| `make verify-all` | dataset valid, `db/schema.sql` konsisten dengan `db/seed.sql`, pratinjau web, uji mandiri skrip D4 (`tools/eval/d4_pengguna.py --self-test`), bahan BAB 5, skrip demo, anotasi galat, aturan deploy, pagar kode dokumen | tidak |
| `cargo test --workspace` | seluruh uji unit & integrasi (jumlahnya dicetak di akhir) | ya |
| `bash tools/e2e/smoke.sh` | alur nyata lewat HTTP: login → unggah → review → approve | ya (server) |
| `cargo run -p po-app -- doctor` | lingkungan siap (Tesseract, Poppler, `ind`, API key, DB) | ya |

`make verify-all` di checkout bersih juga membangun `db/app.db` sendiri bila belum ada.

---

## 9. Kalau ada yang gagal

| Gejala | Sebab | Perbaikan |
|---|---|---|
| Mengubah `.env` tidak berpengaruh | biner membaca environment, bukan `.env` | `set -a; source .env; set +a` lalu jalankan ulang (lihat §3) |
| Login "berhasil" lalu langsung logout | `.env`: `COOKIE_SECURE=1` padahal diakses lewat `http://` | setel kosong/`0`, restart server |
| `table users already exists` saat `serve`/`migrate` | `db/app.db` dibangun `make db` (tanpa `_sqlx_migrations`) | `make db-reset && make migrate` |
| `ModuleNotFoundError: reportlab` / `PIL` | dependensi Python belum dipasang | `make setup-py` (atau `make setup-venv`) |
| `error: externally-managed-environment` | PEP 668 (Debian/Ubuntu/Fedora baru) | `make setup-venv && source .venv/bin/activate` |
| `error: linker 'cc' not found` (Linux) | `build-essential` belum ada | `sudo apt install build-essential` |
| `pdftoppm: command not found` | Poppler belum ada | `sudo apt install poppler-utils` / `brew install poppler` / `scoop install poppler` |
| `tesseract` OK tapi `ind` tidak ditemukan | `tesseract-ocr-ind`/`tesseract-lang` belum ada, atau `TESSDATA_PREFIX` salah | pasang paket bahasanya; `ls $TESSDATA_PREFIX | grep ind` |
| `OCR_ENGINE=tesseract` tapi biner menolak start | dibangun tanpa fitur | `cargo build -p po-app --features tesseract` |
| Port 3000 dipakai | proses lain | `BIND_ADDR=127.0.0.1:8080 cargo run -p po-app -- serve` |
| `make: command not found` (Windows) | Makefile butuh `make` | pakai tabel [§2](#2-peta-perintah-make--perintah-mentah), atau WSL2 |
| `bash: command not found` | skrip `tools/*.sh` butuh bash | WSL2, atau Git Bash |
| Unggahan hilang setelah restart Docker | tanpa volume | compose sudah memakai volume `data`; jangan hapus dengan `-v` |

---

## 10. Status bukti (jujur)

- **Linux**: seluruh langkah §4a adalah yang dipakai CI (`ubuntu-latest`) untuk `build + test`,
  `e2e web`, dan `build image + uji asap`.
- **macOS / Windows**: **belum** dijalankan di CI. Perintahnya disusun dari dependensi yang
  benar-benar dipakai repo (Poppler, Tesseract+`ind`, Rust stable) dan dari cara paket masing-masing
  OS menyediakannya. Kalau ada langkah yang berbeda di mesin Anda, catat di
  `docs/progress.md` supaya dokumen ini ikut diperbaiki — jangan diamkan.
- **Windows native** sengaja tidak disebut "didukung": `Makefile` dan `tools/*.sh` memakai bash.
  Jalur yang didukung adalah WSL2 atau Docker.
