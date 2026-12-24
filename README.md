# 🧾 rust-po-extract

**Sistem Administrasi Pengadaan** — mengekstrak data *Purchase Order* (PO) dari PDF/gambar
memakai **OCR + Large Language Model**, lalu menyerahkannya ke manusia untuk diperiksa dan
diputuskan. Ditulis sepenuhnya dengan **Rust**; antarmukanya HTML dari server (tanpa JavaScript).

![CI](https://github.com/chlayverts/rust-po-extract/actions/workflows/ci.yml/badge.svg)
![Rust](https://img.shields.io/badge/Rust-stable-000000?style=flat-square&logo=rust&logoColor=white)
![Axum](https://img.shields.io/badge/Axum-0.7-3f3f46?style=flat-square)
![SQLite](https://img.shields.io/badge/SQLite-3-003B57?style=flat-square&logo=sqlite&logoColor=white)
![Docker](https://img.shields.io/badge/Docker_Compose-v2-2496ED?style=flat-square&logo=docker&logoColor=white)
![Tanpa JS](https://img.shields.io/badge/klien-0%20KB%20JS-2ea043?style=flat-square)
![Lisensi](https://img.shields.io/badge/lisensi-MIT-2ea043?style=flat-square)
![OpenAPI](https://img.shields.io/badge/kontrak-OpenAPI_3.1-6BA539?style=flat-square&logo=openapiinitiative&logoColor=white)

> **Judul:** Implementasi *Large Language Model* dan *Optical Character Recognition* untuk
> Ekstraksi Informasi *Purchase Order* pada Sistem Administrasi Pengadaan Berbasis Web.

> [!IMPORTANT]
> **Aturan yang tidak boleh dilanggar sistem ini**
> 1. **Keputusan akhir hanya oleh manusia.** Tidak ada jalur otomatis ke status `approved`.
> 2. **Uang selalu bilangan bulat rupiah (`i64`)** — tidak pernah `f64`.
> 3. **Angka BAB 5 hanya dari `cargo run -p eval`** — tidak pernah dikira-kira.

---

## 🧭 Isi dokumen ini

1. [Pilih jalur Anda](#pilih-jalur-anda) — 60 detik
2. [Jalur A: Docker (tanpa memasang Rust)](#jalur-a-docker-tanpa-memasang-rust)
3. [Jalur B: jalankan native — Linux / macOS / Windows](#jalur-b-jalankan-native--linux--macos--windows)
4. [Arsitektur sistem](#arsitektur-sistem)
5. [Struktur repo](#struktur-repo)
6. [Perintah sehari-hari](#perintah-sehari-hari)
7. [Verifikasi, uji, dan evaluasi](#verifikasi-uji-dan-evaluasi)
8. [Kalau ada yang gagal](#kalau-ada-yang-gagal)
9. [Dokumentasi lengkap](#dokumentasi-lengkap)
10. [Status pengerjaan](#status-pengerjaan)

---

## Pilih jalur Anda

| Saya ingin… | Jalur | Butuh waktu | Yang perlu terpasang |
|---|---|---|---|
| 👀 **Melihat sistemnya jalan** hari ini | [**Docker**](#jalur-a-docker-tanpa-memasang-rust) | ~10 menit | Docker Desktop / Docker Engine |
| 🦀 **Mengembangkan / membaca kodenya** | [**Native**](#jalur-b-jalankan-native--linux--macos--windows) | ~20–30 menit | Rust, Python 3, Tesseract, Poppler |
| 🎤 **Demo sidang 10 menit, offline** | `make demo` — lihat bagian **Demo sidang** di Jalur B | ~5 menit | Rust (sekali saja, untuk build) |

> [!TIP]
> Tidak yakin harus mulai dari mana? Jalankan **Docker** dulu. Kalau sudah melihat tabel PO
> dan halaman review, baru pasang Rust — keputusan itu lebih mudah setelah melihat barangnya.

---

## Jalur A: Docker (tanpa memasang Rust)

Image sudah memuat **Tesseract + `ind.traineddata` + Poppler**; tidak ada yang perlu dipasang
selain Docker. Migrasi database dijalankan otomatis saat container start.

### 1. Prasyarat

| OS | Cara memasang Docker |
|---|---|
| **Windows** | [Docker Desktop](https://www.docker.com/products/docker-desktop/) — aktifkan **WSL 2** saat diminta |
| **macOS** | [Docker Desktop](https://www.docker.com/products/docker-desktop/) (Apple Silicon / Intel otomatis) |
| **Linux** | `sudo apt install docker.io docker-compose-v2 && sudo usermod -aG docker $USER` (keluar–masuk sekali), atau [Docker Engine resmi](https://docs.docker.com/engine/install/) |

Pastikan `docker compose version` menjawab **v2.x**.

### 2. Siapkan berkas `.env`

```bash
git clone https://github.com/chlayverts/rust-po-extract.git
cd rust-po-extract
cp .env.example .env          # Windows PowerShell: Copy-Item .env.example .env
```

Buka `.env`, ubah **dua** baris ini untuk pemakaian lokal `http://localhost:3000`:

```dotenv
COOKIE_SECURE=0     # bawaan compose = 1 (HTTPS). Di HTTP polos, login akan "berhasil" lalu logout.
TRUST_PROXY=0       # hanya 1 bila benar-benar di belakang Caddy/Nginx milik sendiri
```

`docker compose up` juga menyalakan layanan `redis` untuk pembatas login bersama; setel
`REDIS_URL=` (kosong) di `.env` bila sengaja ingin hitungan percobaan login disimpan di
memori proses — benar untuk satu container, tetapi dua replika berarti dua kali jatah.

### 3. Bangun dan nyalakan

```bash
docker compose up -d --build      # build pertama 3–5 menit
docker compose ps                 # tunggu kolom STATUS = healthy
```

### 4. Buat akun (akun contoh di `db/seed.sql` **tidak** bisa dipakai masuk)

```bash
docker compose exec app po-app create-user \
  --email admin@pengadaan.local --name Administrator --role admin \
  --password 'GantiIni123!'
```

Peran yang tersedia: `admin`, `staf` (boleh mengoreksi & memutuskan), `pimpinan` (hanya melihat).

### 5. Buka aplikasi

👉 **http://localhost:3000** — masuk dengan email dan kata sandi di langkah 4.

Untuk mengekstrak dokumen: buka **/upload**, unggah PDF/JPG/PNG, lalu biarkan layanan
`worker` memprosesnya otomatis (interval 10 detik) — atau picu manual:

```bash
docker compose exec app po-app extract-queue --limit 5
```

### 6. Data, cadangan, dan berhenti

```bash
docker compose exec app po-app status          # ringkasan PO per status

# Cadangan: satu perintah. Skripnya menghentikan penulis, menyalin SELURUH volume
# (bukan app.db saja — database berjalan dalam WAL), memverifikasi arsip, lalu
# menghidupkan layanan lagi lewat trap.
sh deploy/backup.sh                             # → backup/data-<UTC>.tar.gz

# Pemulihan (menolak menimpa volume berisi tanpa --paksa):
# sh deploy/restore.sh backup/data-<UTC>.tar.gz

docker compose down                            # berhenti (data tetap ada di volume)
docker compose down -v                         # ⚠️ berhenti DAN menghapus semua data
```

> Nama volume mengikuti nama folder proyek (`po-extract_data` untuk folder `rust-po-extract`).
> Periksa dengan `docker volume ls` bila berbeda. Prosedur pemulihan: `docs/14` — dan uji
> sekali sebelum Anda benar-benar membutuhkannya.

| Hal | Keterangan |
|---|---|
| Database & unggahan | di volume `data` → `/data/app.db` dan `/data/uploads` |
| Port | sengaja hanya `127.0.0.1:3000`. Akses publik **wajib** lewat reverse proxy yang menangani TLS (`deploy/Caddyfile`, `docs/14`). |
| Log | `docker compose logs -f app` |

> [!WARNING]
> Jangan mengubah `ports` menjadi `3000:3000` lalu membukanya ke internet. Cookie sesi akan
> terkirim lewat HTTP polos. Rincian ancaman & mitigasi: [`SECURITY.md`](SECURITY.md).

---

## Jalur B: jalankan native — Linux / macOS / Windows

Panduan langkah-demi-langkah yang lebih rinci (termasuk Fedora, Arch, dan pemecahan masalah):
**[`docs/00-mulai-cepat.md`](docs/00-mulai-cepat.md)**.

### B0. Yang dibutuhkan (semua OS)

| Kebutuhan | Untuk apa | Kalau tidak ada |
|---|---|---|
| **Rust stable** (via `rustup`) | membangun aplikasi | tidak ada biner sama sekali |
| **Python 3.10+** | dataset sintetis & verifikasi | `make dataset` gagal |
| **Poppler** (`pdftotext`, `pdftoppm`) | membaca PDF | semua PO ber-PDF gagal |
| **Tesseract + `ind.traineddata`** | OCR sungguhan | hanya mode `mock` yang jalan |
| `bash` + `make` | skrip & Makefile | pakai perintah mentah di [§6](#perintah-sehari-hari) |

### B1. Linux — Ubuntu / Debian

```bash
sudo apt update
sudo apt install -y build-essential pkg-config clang libssl-dev make git \
    tesseract-ocr tesseract-ocr-ind libtesseract-dev libleptonica-dev \
    poppler-utils python3 python3-pip python3-venv

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

**Fedora:** `sudo dnf install -y gcc gcc-c++ make pkgconf-pkg-config clang openssl-devel tesseract tesseract-langpack-ind tesseract-devel leptonica-devel poppler-utils python3 python3-pip git`
**Arch:** `sudo pacman -S --needed base-devel clang openssl pkgconf tesseract tesseract-data-ind leptonica poppler python python-pip git`

### B2. macOS

```bash
xcode-select --install                                   # clang + make
brew install pkg-config tesseract tesseract-lang leptonica poppler python@3.12 git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

Lokasi `tessdata` di macOS **berbeda** dari Linux: `$(brew --prefix)/share/tessdata`
(Apple Silicon `/opt/homebrew/...`, Intel `/usr/local/...`).

> [!NOTE]
> Kalau `make` bawaan macOS (BSD make) menolak sintaks Makefile ini, `brew install make`
> lalu pakai `gmake`, atau langsung pakai perintah mentah di [§6](#perintah-sehari-hari).

### B3. Windows — gunakan WSL 2 (disarankan)

```powershell
wsl --install -d Ubuntu          # PowerShell sebagai Administrator, lalu restart
```

Buka **Ubuntu** dari Start Menu, lalu ikuti **persis B1** di dalam WSL. Dua jebakan:

- Simpan repo di `~/` **di dalam WSL**, bukan di `/mnt/c/...` (build 5–10× lebih cepat, izin berkas benar).
- Jangan mencampur Rust Windows dan Rust WSL: `which cargo` harus menunjuk `~/.cargo/bin/cargo`.

PowerShell native hanya bisa sebagian: `cargo` dan `python` jalan, tetapi `make` dan
`tools/*.sh` butuh bash. Untuk Windows, **Docker** atau **WSL 2** adalah jalur yang didukung.

### B4. Langkah yang sama untuk semua OS

```bash
git clone https://github.com/chlayverts/rust-po-extract.git && cd rust-po-extract

make setup                      # buat .env + folder unggahan, pasang dependensi Python
make dataset                    # 200 dokumen PO sintetis + ground truth (±45 detik)
cargo build --workspace         # build pertama 3–6 menit

make db-reset && make migrate   # database lewat migrasi Rust (bukan 'make db')
PO_PASSWORD='GantiIni123!' make user
make serve                      # 👉 http://localhost:3000
```

> [!IMPORTANT]
> **`.env` tidak dibaca otomatis.** Aplikasi membaca *environment*; hanya `docker compose`
> yang memuat `.env` sendiri. Untuk jalur native, muat dulu sebelum menjalankan:
>
> ```bash
> set -a; source .env; set +a
> ```
>
> Tanpa ini, `OCR_ENGINE=tesseract` atau `OPENAI_API_KEY=...` di `.env` **tidak berpengaruh**,
> dan Anda akan mengira OCR-nya rusak.

### Memakai OCR & LLM sungguhan (bukan mock)

```dotenv
# .env
OCR_ENGINE=tesseract
TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata     # macOS: $(brew --prefix)/share/tessdata
LLM_PROVIDER=openai
LLM_MODEL=gpt-4o-mini
OPENAI_API_KEY=sk-...
```

```bash
set -a; source .env; set +a
cargo build -p po-app --features tesseract   # OCR asli butuh fitur ini
cargo run -p po-app -- doctor                # semua baris harus ✔ (exit 0)
```

### 🎤 Demo sidang (offline, tanpa internet)

```bash
make demo            # database terpisah demo/demo.db, OCR+LLM mock, server di :3000
# akun: admin@pengadaan.local / demo-sidang-2026
```

> Akun di atas **dibuat oleh `make demo`** ke database `demo/demo.db` — bukan akun bawaan
> repo. Di container Docker (`/data/app.db`) akun itu tidak ada; buat sendiri dengan
> `docker compose exec app po-app create-user ...` (langkah 4 di atas).

Demo memakai **database sendiri** (`demo/demo.db`) yang selalu dibangun lewat migrasi, jadi
aman dijalankan berulang kali dan tidak menyentuh data kerja Anda. Alur presentasinya:
[`docs/12`](docs/12-panduan-demo-sidang.md).

---

## Arsitektur sistem

```mermaid
flowchart LR
    B["Browser<br/>HTML dari server — 0 KB JS"] -->|"GET/POST"| A["po-app<br/>Axum 0.7 · sesi · RBAC · CSRF"]
    A -->|"unggah berkas"| S[("uploads/<br/>nama = SHA-256")]
    A -->|"baris antrean"| J[("extraction_jobs")]
    W["worker<br/>extract-queue"] --> J
    W --> P1["ingest<br/>PDF → gambar"] --> P2["OCR<br/>Tesseract ind+eng"] --> P3["LLM<br/>OpenAI / Gemini / Groq / mock"] --> P4["validasi V1–V8<br/>normalisasi · confidence"]
    P4 --> D[("SQLite<br/>10 tabel")]
    A --> D
    P3 <--> X["API LLM (cloud)"]
    A -->|"halaman review"| R["Manusia<br/>koreksi · setujui / tolak"]
    R -->|"audit_entries"| D
```

**Alur satu dokumen:**

| # | Tahap | Crate / berkas | Keluaran |
|---|---|---|---|
| 1 | Unggah & validasi awal (ekstensi, isi berkas, batas 20 MB) | `crates/po-app/src/web/handlers/upload.rs` | baris `attachments` (SHA-256) |
| 2 | Masuk antrean | `extraction_jobs` (status `queued`) | job id |
| 3 | PDF → gambar 300 dpi | `po-app/pipeline.rs` + Poppler | gambar halaman |
| 4 | OCR | `po-ocr` (Tesseract / mock / text-layer) | teks + bounding box |
| 5 | Ekstraksi JSON ketat | `po-llm` + `prompts/v2` | `RawExtraction` |
| 6 | Normalisasi & validasi V1–V8 | `po-core` (tanpa I/O) | `PurchaseOrder` bersih + temuan |
| 7 | Skor keyakinan & prioritas | `po-core::confidence` | `needs_review` / `auto_accepted` |
| 8 | **Keputusan manusia** | `crates/po-app/src/web/handlers/review.rs` | `approved` / `rejected` + `audit_entries` |

```mermaid
flowchart TD
    core["po-core<br/>domain, uang i64, validasi — tanpa I/O"]
    db["po-db<br/>sqlx, repository, migrasi"]
    auth["po-auth<br/>argon2id, sesi, peran"]
    ocr["po-ocr<br/>OcrEngine"]
    llm["po-llm<br/>LlmProvider"]
    app["po-app<br/>Axum + CLI"]
    eval["eval<br/>E0–E7"]

    core --> db
    core --> auth
    core --> ocr
    core --> llm
    db --> app
    auth --> app
    ocr --> app
    llm --> app
    core --> eval
    db --> eval
    llm --> eval
```

**Aturan dependensi** (supaya kode mudah dijelaskan saat sidang): `po-core` **tidak** boleh
bergantung pada crate lain dan **tidak** boleh melakukan I/O — semua aturan bisnis PO ada di
sana dan 100% dapat diuji. Hanya `po-app` dan `eval` yang boleh menjadi biner.

---

## Struktur repo

```text
rust-po-extract/
├── crates/
│   ├── po-core/      💰 uang (i64), tanggal Indonesia, NPWP, validasi V1–V8, confidence
│   ├── po-db/        🗄️ sqlx: model, repository, migrasi (10 tabel)
│   ├── po-auth/      🔐 argon2id, sesi server-side (hash token), peran & hak akses
│   ├── po-ocr/       👁️ OcrEngine: Tesseract (fitur opsional), text-layer PDF, mock
│   ├── po-llm/       🧠 LlmProvider: OpenAI/Gemini/Groq + mock, pemuat prompt, retry
│   └── po-app/       🚀 biner utama: CLI + Axum (SSR) + JSON API + pipeline
│       └── src/web/  templates.rs (HTML + esc), handlers/, auth_mw.rs, server.rs
├── eval/             📊 biner evaluasi: E0–E7, metrik per field, lembar percobaan
├── spike/leptos/     🧪 spike WASM (Leptos 0.8, baca-saja) — di luar workspace & CI
├── db/               schema.sql (DDL baca-manusia), seed.sql, app.db (dibangun)
├── migrations/       0001–0004 untuk sqlx
├── data/
│   ├── synthetic/    dataset 200 PO (dibangun, tidak di-commit)
│   └── ground_truth/ PO asli dianonimkan (diisi manual)
├── tools/
│   ├── dataset/      build.py (generator), verify.py, render_po.py
│   ├── db/           init_sqlite.py (bangun + periksa database)
│   ├── e2e/          smoke.sh (alur HTTP nyata)
│   └── spike/        leptos.sh (jalankan spike WASM)
├── api/openapi.yaml  📜 kontrak JSON API (divalidasi terhadap router oleh CI)
├── prompts/          prompt ekstraksi v1 & v2
├── deploy/           Caddyfile (TLS reverse proxy)
├── docs/             00–20: mulai cepat → arsitektur → QA & keamanan → audit
├── .github/workflows/ci.yml, docker.yml
├── Dockerfile · docker-compose.yml · Makefile
├── audit.toml · deny.toml        🔐 kebijakan kerentanan & lisensi dependensi
├── SECURITY.md · CONTRIBUTING.md · CHANGELOG.md · LICENSE
```

---

## Perintah sehari-hari

| Tujuan | `make` | Perintah mentah |
|---|---|---|
| Lihat semua target | `make` / `make help` | — |
| Siapkan `.env` + Python | `make setup` | `cp .env.example .env` · `pip install -r tools/requirements.txt` |
| Dataset 200 dokumen | `make dataset` | `python3 tools/dataset/build.py` |
| Bangun | `make build` | `cargo build --workspace` |
| Format + clippy + check | `make check` | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings` |
| Uji | `make test` | `cargo test --workspace` |
| Migrasi / isi data | `make migrate` · `make seed-synthetic` | `cargo run -p po-app -- migrate` · `-- seed-synthetic` |
| Cek lingkungan | `make doctor` | `cargo run -p po-app -- doctor` |
| Nyalakan server | `make serve` | `cargo run -p po-app -- serve` |
| Proses antrean unggahan | `make queue` | `cargo run -p po-app -- extract-queue` |
| Buat akun | `make user` | `PO_PASSWORD='...' cargo run -p po-app -- create-user --email ... --role admin` |
| Daftar akun / setel ulang sandi | — | `cargo run -p po-app -- users` · `PO_PASSWORD='...' cargo run -p po-app -- reset-password --email ...` |
| Ekstraksi gagal | — | `cargo run -p po-app -- retry-failed` — satu kesempatan lagi per permintaan; kegagalan sesaat sudah dicoba otomatis 2× dulu |
| Verifikasi tanpa Rust | `make verify-all` | `python3 tools/dataset/verify.py` + `python3 tools/db/init_sqlite.py --verify-only` |
| Demo sidang | `make demo` | `bash tools/demo/sidang.sh` |

---

## Verifikasi, uji, dan evaluasi

| Perintah | Yang dibuktikan | Butuh Rust? |
|---|---|---|
| `make verify-all` | dataset valid, skema ↔ seed konsisten, pratinjau web, uji D4, bahan BAB 5, skrip demo, aturan deploy, pagar kode Markdown, angka dokumentasi | ❌ |
| `cargo test --workspace` | **459 uji** unit & integrasi di 7 crate | ✅ |
| `bash tools/e2e/smoke.sh` | alur HTTP nyata: login → unggah → ekstraksi → review → setujui | ✅ |
| `make atribut-crate` | setiap akar crate (`lib`, `main`, `bin/*`) memasang `#![forbid(unsafe_code)]` | ❌ |
| `make eval-siap` | ground truth layak pakai (skema, uang integer, tanggal ISO, nomor unik) + kesiapan E1–E4 | ❌ |
| `make api-validate` | `api/openapi.yaml` sah **dan** cocok dengan rute `/api/*` yang terpasang | ❌ |
| `cargo run -p po-app -- doctor` | Tesseract, Poppler, `ind`, kunci API, database | ✅ |
| `cargo run -p eval -- --provider mock` | metrik akurasi E1 per field (tanpa API key) | ✅ |
| `cargo run -p eval -- compare --prompts v1,v2` | E2: bandingkan versi prompt (butuh provider sungguhan) | ✅ |

Setiap commit, `ci.yml` menjalankan **14 job**: `build + test` (7 crate), `e2e web`, `fmt + clippy
(wajib)`, `RUSTSEC (cargo audit)`, `lisensi & sumber dependensi (cargo-deny)`, `cakupan uji
(cargo-llvm-cov)`, `make verify-all` (termasuk kontrak OpenAPI), `aksesibilitas (axe-core)`,
`kinerja p50/p95`, `gerbang kualitas (wajib)`, `SBOM (CycloneDX)`, `eval E0 (mock)`,
`tangkapan layar`, dan `kunci dependensi`. `docker.yml` menambah `build image + uji asap`, dan CodeQL berjalan terpisah.

**Delapan** di antaranya wajib untuk menggabung PR (ruleset `proteksi-main`): `build + test`,
`e2e web`, `fmt + clippy`, `RUSTSEC`, `cargo-deny`, `cakupan uji`, `make verify-all`, dan
`gerbang kualitas (wajib)`. Sisanya pemberi sinyal — pemisahan itu beserta alasannya ada di
[`docs/20`](docs/20-audit-sistem.md) §2. Gerbang itu menolak hasil apa pun selain `success`,
termasuk job yang *skipped* — yang oleh GitHub dianggap lulus; ia mewakili `aksesibilitas
(axe-core)` dan `kinerja p50/p95`, sehingga keduanya kini benar-benar memblokir. Angka cakupan
tersimpan sebagai artefak `cakupan-lcov`, bukan klaim.

---

## Kalau ada yang gagal

| Gejala | Sebab | Perbaikan |
|---|---|---|
| Login "berhasil" lalu langsung logout | `COOKIE_SECURE=1` tapi diakses lewat `http://` | setel `0`/kosong, restart |
| `table users already exists` | `db/app.db` dibangun `make db` (tanpa `_sqlx_migrations`) | `make db-reset && make migrate` |
| Perubahan `.env` tidak berpengaruh | aplikasi membaca environment, bukan berkas | `set -a; source .env; set +a` |
| `ModuleNotFoundError: reportlab` | dependensi Python belum ada | `make setup-py` |
| `externally-managed-environment` (PEP 668) | pip global dikunci distro | `make setup-venv && source .venv/bin/activate` |
| `pdftoppm: command not found` | Poppler belum terpasang | `apt install poppler-utils` / `brew install poppler` |
| `OCR_ENGINE=tesseract` menolak start | biner dibangun tanpa fitur | `cargo build -p po-app --features tesseract` |
| Port 3000 dipakai | proses lain | `BIND_ADDR=127.0.0.1:8080 cargo run -p po-app -- serve` |
| `make: command not found` (Windows) | Makefile butuh `make` | WSL 2 / Docker, atau perintah mentah [`§6`](#perintah-sehari-hari) |

Tabel lengkap 13 gejala: [`docs/00`](docs/00-mulai-cepat.md) §9.

---

## Dokumentasi lengkap

| Dokumen | Isi |
|---|---|
| [`docs/00-mulai-cepat.md`](docs/00-mulai-cepat.md) | 🚀 Mulai cepat per OS + peta perintah + pemecahan masalah |
| [`docs/01-analisis-judul.md`](docs/01-analisis-judul.md) | 📌 Bedah judul, rumusan masalah, batasan, pemetaan bab |
| [`docs/02-arsitektur-sistem.md`](docs/02-arsitektur-sistem.md) | 🏗️ Arsitektur, alur pipeline, keputusan teknis |
| [`docs/03-model-data-dan-validasi.md`](docs/03-model-data-dan-validasi.md) | 🧮 Skema JSON PO, normalisasi, validasi V1–V8, confidence |
| [`docs/04-panduan-implementasi-rust.md`](docs/04-panduan-implementasi-rust.md) | 🧩 Kerangka kode: crate, Axum SSR, Tesseract, LLM provider |
| [`docs/05-rencana-kerja.md`](docs/05-rencana-kerja.md) | 🗓️ Timeline, milestone, risiko |
| [`docs/06-pengujian-dan-evaluasi.md`](docs/06-pengujian-dan-evaluasi.md) | 🧪 Dataset, eksperimen, metrik, uji SUS |
| [`docs/07-setup-dan-database.md`](docs/07-setup-dan-database.md) | 🗄️ Setup dari nol, struktur database, verifikasi |
| [`docs/08-pipeline-ekstraksi.md`](docs/08-pipeline-ekstraksi.md) | ⚙️ Pipeline OCR→LLM→validasi, `extract`, `doctor`, `eval` |
| [`docs/09-web-dan-ulasan.md`](docs/09-web-dan-ulasan.md) | 🖥️ Lapisan web, auth & RBAC, halaman review, batas keamanan |
| [`docs/10-eksperimen-dan-pratinjau.md`](docs/10-eksperimen-dan-pratinjau.md) | 🔬 Harness E0–E6b, manifest, ketahanan berkas, pratinjau |
| [`docs/11-bahan-bab4-bab5.md`](docs/11-bahan-bab4-bab5.md) | 📝 Kerangka BAB 4–5: sumber tiap angka, alur `make bab5`, jawaban pertanyaan penguji |
| [`docs/12-panduan-demo-sidang.md`](docs/12-panduan-demo-sidang.md) | 🎤 Demo 10 menit + checklist uji coba terbatas (pilot) |
| [`docs/13-ringkasan-sesi.md`](docs/13-ringkasan-sesi.md) | 🧾 Ringkasan sesi kerja terakhir: apa yang selesai, bug yang ditemukan, yang belum |
| [`docs/14-deploy.md`](docs/14-deploy.md) | ☁️ Deploy VPS/Docker, reverse proxy, variabel lingkungan |
| [`docs/15-qa-security-checkpoint.md`](docs/15-qa-security-checkpoint.md) | 🔐 QA & keamanan: temuan, perbaikan, pengecualian yang tercatat |
| [`docs/16-keputusan-web-axum-ssr.md`](docs/16-keputusan-web-axum-ssr.md) | 🧭 Keputusan: SSR Axum + JSON API, Leptos ditunda |
| [`docs/17-spike-leptos-wasm.md`](docs/17-spike-leptos-wasm.md) | 🧪 Spike WASM: cara jalan, lembar ukur, langkah promosi |
| [`docs/18-kontrak-api-json.md`](docs/18-kontrak-api-json.md) | 📜 Kontrak `/api/*`: bentuk data, galat, dan cara dijaga otomatis |
| [`docs/19-lembar-kerja-pilot.md`](docs/19-lembar-kerja-pilot.md) | 👥 Lembar kerja pilot: SUS, waktu penyelesaian, aturan *ground truth* |
| [`docs/20-audit-sistem.md`](docs/20-audit-sistem.md) | 🔍 Audit status: apa yang **terbukti** CI, apa yang hijau tetapi tidak membuktikan, dan yang belum diperiksa |
| [`docs/progress.md`](docs/progress.md) | 🗓️ Log progres per sesi kerja — bahan mentah BAB 4 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 🤝 Cara berkontribusi: alur PR, job wajib, dan berkas yang harus ikut berubah |
| [`CHANGELOG.md`](CHANGELOG.md) | 🏷️ Riwayat versi (Keep a Changelog) |
| [`SECURITY.md`](SECURITY.md) | 🛡️ Model ancaman, kebijakan, dan batas pemakaian yang jelas |
| [`docs/README.md`](docs/README.md) | 📚 Urutan membaca dokumen |

---

## Status pengerjaan

| Bagian | Status |
|---|---|
| Dokumen 01–20 | ✅ lengkap |
| `po-core` (uang, tanggal ID, NPWP, V1–V8, confidence) | ✅ + uji |
| Database, migrasi 0001–0004, repository | ✅ terverifikasi |
| Dataset sintetis 200 PO (150 normal / 50 mendesak) | ✅ terverifikasi |
| Pipeline OCR→LLM→validasi→skor + antrean | ✅ |
| Web: SSR, sesi, RBAC, CSRF, pembatas login, review HITL | ✅ uji e2e |
| CLI: `users`, `reset-password`, `create-user`, parsing argumen | ✅ biner sungguhan ([`tests/cli.rs`](crates/po-app/tests/cli.rs)) — `main.rs` 0 % → 28 %, `cli.rs` 0 % → 40 % cakupan |
| Konkurensi dua penulis (web + worker, satu file SQLite) | ✅ `crates/po-db/tests/konkurensi.rs`: autocommit, transaksi tulis, dan pola `create_job` (baca-lalu-tulis) — 0 `SQLITE_BUSY`, 0 baris hilang |
| Bentuk respons penyedia (OpenAI/Gemini) | ✅ `crates/po-llm/tests/fixtures/*.json` + uji HTTP lokal: sukses, terpotong, penolakan model, kuota habis, blokir filter, 400 |
| `eval` E0–E7 + uji ketahanan berkas | ✅ kode + CI |
| Hardening: audit RUSTSEC nol kerentanan, WAL, CSP, TRUST_PROXY | ✅ |
| Kebijakan lisensi dependensi (`cargo-deny`) + kontrak API (`openapi.yaml`) | ✅ tertaut ke CI |
| Cakupan uji (`cargo-llvm-cov`, seluruh workspace) | 📊 **73,32 % baris** · 75,29 % fungsi · 72,42 % region — diukur CI, dengan ambang **71,5 %** yang memblokir (`.github/cakupan-minimum`) |
| Antarmuka Leptos (WASM) | 🧪 spike baca-saja di `spike/leptos/` — belum dipromosikan ([`docs/16`](docs/16-keputusan-web-axum-ssr.md)) |
| Uji coba pilot dengan pengguna nyata | ⬜ belum dijalankan ([`docs/12`](docs/12-panduan-demo-sidang.md) §9) |

---

## Keamanan

- API key LLM hanya di server (environment), tidak pernah sampai ke browser.
- Cookie sesi `HttpOnly` + `SameSite=Lax`; `Secure` diaktifkan lewat `COOKIE_SECURE=1` saat HTTPS.
- CSP `script-src 'none'` — aplikasi tidak memuat JavaScript sama sekali, jadi `'none'` dipakai
  apa adanya (bukan `'self' 'unsafe-inline'` seperti sebelumnya).
- HSTS dipasang reverse proxy (`deploy/Caddyfile`, `max-age=31536000`). Aplikasi tidak dapat
  memasangnya dengan jujur: ia tidak tahu apakah diakses lewat HTTPS.
- `serve` memperingatkan di log bila `COOKIE_SECURE` tidak disetel padahal bind bukan loopback —
  salah setel keamanan harus berisik saat start, bukan ditemukan saat audit.
- CSRF dijaga lewat `Origin`/`Referer`/`Sec-Fetch-Site` untuk semua `POST`.
- Pembatas percobaan login per (IP + akun) dan per IP. Hitungannya disimpan di Redis
  (`REDIS_URL`, disediakan `docker-compose.yml`) sehingga tidak berlipat antar-replika dan
  tidak hilang saat restart; tanpa `REDIS_URL` ia kembali ke memori proses. Bila Redis mati,
  hitungan jatuh ke memori (bukan terbuka) dan kegagalannya terlihat di `/metrics`.
- Satu advisory RustSec yang tersisa bersifat *unmaintained* (bukan kerentanan), dicatat lengkap
  dengan rencana keluar di [`audit.toml`](audit.toml).

Laporkan masalah keamanan sesuai [`SECURITY.md`](SECURITY.md), bukan lewat issue publik.

## Lisensi

MIT — dapat disesuaikan dengan ketentuan kampus.
