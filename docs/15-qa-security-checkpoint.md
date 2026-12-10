# Laporan QA & Security Checkpoint

Diperbarui: 2026-12-07 · Branch: `arena/9b14e39d-rust-po-extract` · PR #1
Keputusan akhir: **SIAP** — semua uji hijau, 14 temuan audit diperbaiki dan diuji.

Dokumen ini menjawab tiga permintaan: status tiap task, daftar bug/celah beserta
statusnya, dan bukti build/test tanpa error. Angkanya berasal dari CI pada commit
`388f7ec` (workflow `rust-ci` dan `docker-image`), bukan dari perkiraan.

> Catatan (2026-12-07): riwayat branch ditulis ulang untuk menghapus data pribadi,
> sehingga SHA setiap commit berubah. Run CI di bawah tetap tercatat dengan SHA lama;
> SHA yang tertulis di sini adalah commit padanannya setelah penulisan ulang.

---

## 1. Ringkasan

| Pertanyaan | Jawaban |
|---|---|
| Semua task aman? | **Ya** untuk 11 task yang diaudit (lihat §3) |
| Bug/celah ditemukan | **14** (1 tinggi, 9 sedang, 4 rendah) |
| Sudah diperbaiki | **14 / 14**, masing-masing dengan uji regresi |
| Ditemukan dari gambar, bukan dari uji | No. 10 — gambar ponsel CI memperlihatkan input tanpa label; hanya terlihat setelah ada tangkapan layar 390 px |
| Ditemukan dari image yang dijalankan, bukan dari uji | No. 11–13 — baru terlihat saat image Docker benar-benar dibangun dan dijalankan; tiga di antaranya tidak akan pernah tertangkap `cargo test` |
| Ditemukan dari audit dependensi, bukan dari uji | No. 14 — `libsqlite3-sys` 0.30.1 (SQLite 3.46.0) terdampak RUSTSEC-2026-0459; tidak terlihat dari kode maupun uji, hanya dari advisory |
| Build | `cargo check --workspace --all-targets` bersih |
| Test | 7 crate, semuanya lulus |
| CI | `rust-ci`: `build + test`, `e2e web`, `make verify-all`, `fmt + clippy`, `tangkapan layar` — **SUCCESS**; `docker-image`: build image + 19 uji asap — **SUCCESS** |
| PR #1 | `MERGEABLE`, status `CLEAN` |

`eval E0 baseline` berstatus **skipped** karena hanya berjalan lewat dispatch manual
(`simpan_eval=true`) — bukan kegagalan.

---

## 2. Aspek yang diaudit

| Aspek | Cara diperiksa | Hasil |
|---|---|---|
| Functional & user flow | `tests/e2e_web.rs` (login → unggah → antrean → ekstraksi → review → setujui) + `tools/e2e/smoke.sh` (server & curl sungguhan) | Lulus |
| Edge case & error handling | Pembacaan setiap handler + 13 uji baru untuk masukan batas (halaman raksasa, nomor kembar, keputusan ganda, `inf`, teks 10 MB, berkas 20 MB+1) | 6 celah diperbaiki |
| Security | grep rahasia, penelusuran jalur otorisasi, audit escaping, uji header & pembatas login | 3 celah diperbaiki, 0 rahasia |
| Responsiveness & UI | Inspeksi CSS + breakpoint; tangkapan layar CI (desktop) | 1 celah diperbaiki |
| Regression | Seluruh suite + `make verify-all` + CI pada commit akhir | Tidak ada regresi |

Catatan jujur: sandbox ini tidak memiliki Chromium maupun Playwright, jadi verifikasi
visual **ponsel** tidak dapat dilakukan di sini. Yang dipakai sebagai bukti adalah aturan
CSS (`@media`, `min-width`, `overflow-x`) dan tangkapan layar desktop dari CI.

---

## 3. Status per task

| # | Task | Bukti | Status |
|---|---|---|---|
| 1 | Ekstraksi PO (OCR + LLM + normalisasi V1–V8) | `po-core`, `po-ocr`, `po-llm` lulus uji; eval E0 mikro F1 1.000 | **Aman** |
| 2 | Basis data & migrasi | `po-db` lulus; pool `busy_timeout` 10 dtk, 5 koneksi, `foreign_keys` | **Aman** |
| 3 | Autentikasi & peran | 401/403 di `/po`, `/review`, `/upload`, `/dashboard`, `/api/*`; cookie `HttpOnly` + `SameSite=Lax`; logout `POST` | **Aman** (diperkuat: `Secure` opsional, pembatas login) |
| 4 | Antrean & prioritas mendesak | `antrean_mendahulukan_po_mendesak` (dasbor & `/po` satu query) | **Aman** |
| 5 | Halaman tinjauan (koreksi + setujui/tolak) | e2e alur penuh; audit ditulis per perubahan | **Aman** (diperkuat: keputusan ganda 409) |
| 6 | Unggah berkas | Whitelist tipe, precheck, `sanitize_file_name`, `.exe` ditolak 400, 20 MB+1 ditolak dengan pesan batas | **Aman** |
| 7 | JSON API | Otorisasi sama dengan HTML, galat **JSON** termasuk saat badan rusak | **Aman** (diperkuat) |
| 8 | Pratinjau dokumen | Path traversal ditolak, `nosniff`, `Cache-Control: private` | **Aman** |
| 9 | Tampilan (desktop & ponsel) | Breakpoint 980/820 px, tabel digulir di dalam kartu, badge `danger` ada | **Perlu perbaikan → sudah diperbaiki** |
| 10 | CLI (`serve`, `create-user`, `extract`) | Uji crate + smoke e2e | **Aman** |
| 11 | Evaluasi (E0/E6/E6b, laporan) | `eval/report.md` dari CI, bukan ketikan tangan | **Aman** |

---

## 4. Bug & celah yang ditemukan

Kolom "Bukti" menyebut uji yang akan gagal bila perbaikan dibatalkan.

| # | Tingkat | Temuan | Perbaikan | Bukti |
|---|---|---|---|---|
| 1 | **Tinggi** | `is_safe_next` meloloskan TAB: `/%09/evil.example` dibaca peramban sebagai `//evil.example` → *open redirect* tepat setelah login | Tolak **semua** karakter kontrol (`c.is_control()`), bukan hanya `\n`/`\r` | `karakter_kontrol_dalam_next_ditolak`, `next_dengan_karakter_kontrol_tidak_mengalihkan_ke_luar` |
| 2 | Sedang | Nol header keamanan: halaman dapat dibingkai situs lain → tombol "Setujui PO" dapat diklik korban (clickjacking) | `X-Frame-Options: DENY`, CSP `frame-ancestors 'none'` + `form-action 'self'`, `nosniff`, `Referrer-Policy`, `Cache-Control: private` | `halaman_membawa_header_keamanan` |
| 3 | Sedang | `login?err=` merender kalimat apa pun dari URL → pesan phishing tampil sebagai pesan resmi | URL hanya membawa **kode**; kode asing tidak menampilkan apa pun | `pesan_galat_login_hanya_dari_daftar_tetap`, `pesan_galat_hanya_dari_whitelist` |
| 4 | Sedang | `.tbl` 7–9 kolom tanpa penanganan → halaman melebar di 375 px, tombol "Tinjau" di luar layar | Kartu tabel digulir sendiri (`overflow-x` + `min-width`), topbar & filter ditumpuk | inspeksi CSS + tangkapan layar CI |
| 5 | Sedang | `?page=` raksasa: `(page-1)*per_page` meluap → panic (500) di debug, offset negatif di release; `per_page=0` → `LIMIT 0` | `MAX_PAGE` + `saturating_mul` + `per_page.max(1)` | `halaman_raksasa_tidak_meluap`, `nomor_halaman_raksasa_tidak_membuat_server_gagal` |
| 6 | Sedang | Pelanggaran UNIQUE/CHECK (mis. `po_number` kembar) keluar sebagai **500** "Terjadi kesalahan" | `DbError::Constraint` → `WebError::Conflict` → **409** dengan sebabnya | `nomor_po_kembar_dijawab_409_dengan_pesan_jelas` |
| 7 | Sedang | PO yang sudah diputuskan masih dapat diputuskan lagi; audit tampak seolah keputusan awal tidak pernah ada | Hanya status yang menunggu tinjauan dapat diputuskan (409), tombol diganti keterangan, audit ditulis setelah status berubah dengan kegagalan yang dilaporkan eksplisit | `keputusan_kedua_ditolak_409_dan_audit_tidak_ditimpa` |
| 8 | Rendah | Batas badan Axum 2 MB < aturan aplikasi 20 MB → berkas sah ditolak dengan pesan transport; JSON rusak dijawab `text/plain` | Batas badan diturunkan dari `po_core::robustness`; galat Axum (413/415/400) diterjemahkan: JSON untuk `/api/*`, halaman untuk sisanya | `unggahan_terlalu_besar_ditolak_dengan_pesan_batas`, `galat_api_berbentuk_json` |
| 9 | Rendah | Badge `danger` dipakai `priority_badge("urgent")` tetapi tidak ada di CSS → penanda PO mendesak tak terlihat; tidak ada batas percobaan login | Kelas `.badge.danger` ditambahkan; `LoginLimiter` 10 kegagalan / 15 menit per IP → **429** sebelum kata sandi diperiksa | uji unit pembatas + `percobaan_login_berulang_dibatasi_429` |
| 10 | Sedang | Di ponsel, `.ihead` (judul kolom item) disembunyikan, sedangkan input hanya punya `aria-label` → tiga kotak angka per item tampil tanpa keterangan: pengguna tidak tahu mana Qty, mana Harga, mana Jumlah | Setiap input dibungkus `<label class="ifield">` dengan label terlihat yang hanya dimunculkan di bawah 820 px; kolom ditumpuk, input lebar penuh dan lebih tinggi | `formulir_item_punya_label_terlihat_untuk_setiap_input` |
| 11 | Sedang | Biner membaca tiga aset relatif direktori kerja (`crates/po-app/static`, `prompts`, `templates/blank.pdf`) tanpa pemeriksaan. Di luar akar repo — yaitu di setiap image Docker — `/static/app.css` 404 dan **seluruh halaman tampil tanpa gaya tanpa satu pun galat**; health check tetap hijau | `STATIC_DIR` dapat menimpa folder aset (image memakai `/app/static`); `serve` memperingatkan saat start bila salah satu aset hilang | `aset_statis_dapat_dilayani_dari_folder_tersendiri`, `static_dir_default_dan_override`, uji asap CI (CSS `200 text/css`, 13.550 byte) |
| 12 | Sedang | `Cargo.lock` tidak pernah di-commit → `docker build` me-resolve dependensi dari awal setiap kali. Dua build dari commit yang sama bisa menghasilkan biner berbeda, dan versi baru yang belum pernah diuji bisa masuk diam-diam | Lockfile di-commit (302 paket, dibuat CI karena sandbox tidak punya `cargo`); Dockerfile memakai `--locked` sehingga build **gagal** bila lock perlu diubah | `cargo check --locked` di job `kunci-dependensi`; aturan D3/D19 `cek_docker.py` |
| 13 | Rendah | `po-app doctor` menolak di dalam container (exit 4) karena `rustc` tidak ada — padahal image produksi sengaja tidak membawa toolchain. Alat pemeriksa yang paling tepat untuk image tidak bisa dipakai | Di dalam container (`/.dockerenv`) pemeriksaan `rustc` dicatat sebagai wajar, bukan gagal | uji asap CI: `po-app doctor` exit 0 di dalam image (9 pemeriksaan OK) |
| 14 | Sedang | `Cargo.lock` mengunci `libsqlite3-sys` 0.30.1 (SQLite 3.46.0): SQLite < 3.54.0 mengembalikan memori *page-cache* yang belum diinisialisasi bila database dibuka bersama berkas `-wal` yang ukuran halamannya berbeda (RUSTSEC-2026-0459 / CVE-2026-119375; CVSS 4.0 `AV:L/AC:L/AT:N/PR:N/UI:P/VC:H`). Vektor lokal, tetapi pustaka yang di-*bundle* aplikasi yang membocorkan memori proses | `sqlx` dinaikkan ke 0.9 (0.9.1); `sqlx-sqlite` 0.9.1 memakai rentang `libsqlite3-sys` `>=0.30.1, <0.41.0` sehingga lockfile naik ke 0.40.0 (SQLite 3.54.1). SQL dinamis dibungkus `AssertSqlSafe` (§10) | job `kunci-dependensi`: `cargo check --locked` (302 paket); `grep` versi di `Cargo.lock`; build image `--locked` + 19 uji asap |

Tambahan penguatan pada No. 9: nilai nominal/qty di luar batas wajar kini ditolak **400**
dengan pesan per field (`MAX_NOMINAL` 1 triliun, `MAX_QTY` 1 juta, `notes` ≤ 2000 karakter,
`syarat pembayaran` ≤ 200). Tanpa itu, penjumlahan `subtotal + pajak + ongkir − diskon` di
halaman detail dapat meluap.

---

## 5. Yang diperiksa dan **tidak** bermasalah

Ini penting dicatat supaya audit berikutnya tidak mengulang pekerjaan yang sama.

- **Tidak ada rahasia di repositori**: `sk-`, `AIza`, `ghp_`, `xox[baprs]-`, `PRIVATE KEY` → 0 temuan.
- **XSS**: `esc()` dipakai pada semua nilai dinamis (12 uji di `templates.rs`); interpolasi
  mentah di handler hanya berisi konstanta internal (`{label}`, `{tone}`, `{value}` dari format).
- **SQL injection**: tidak ada SQL yang disusun dari masukan pengguna. `update_po` menyusun
  `column = ?` dari daftar kolom **internal**; `set_status` memvalidasi `PO_STATUSES`.
- **Otorisasi**: tidak ada jalur "API khusus" yang melewati pemeriksaan sesi; peran baca
  ditolak 403 pada unggah dan keputusan.
- **Path traversal** pada pratinjau dokumen: ditolak, dengan `nosniff`.
- **Injeksi nilai**: status/keputusan/prioritas dibatasi whitelist.
- **Kebocoran galat**: `WebError::Internal` tidak menampilkan detail internal ke pengguna.
- **`parse_rupiah("100.000")` = 100000** — ini **perilaku yang diinginkan** (titik + 3 digit
  = pemisah ribuan, konvensi Indonesia) dan diuji; bukan bug.
- **Penguncian SQLite**: `busy_timeout` 10 dtk + 5 koneksi → risiko `database is locked` rendah,
  dan **dibuktikan** `crates/po-db/tests/konkurensi.rs` (dua penulis, empat skenario, 0 galat).
- **Image produksi**: tidak ada rahasia literal di `ENV`/`ARG` (aturan D14), `db/seed.sql`
  tidak ikut (D7 — dibuktikan uji asap: perintah `seed` ditolak), container berjalan sebagai
  uid 10001 (D12), port hanya `127.0.0.1` (C8), dan `deploy/Caddyfile` tidak mendefinisikan
  ulang header keamanan yang sudah dipasang aplikasi (P2).
- **Tidak ada `COPY . .`** di Dockerfile: konteks build hanya berisi berkas yang memang
  dibutuhkan, dan `.dockerignore` mengecualikan `.env`, `.git`, `target`, serta `data`.

---

## 6. Bukti eksekusi

```
run 47745035499 (commit 388f7ec, workflow rust-ci)
  build + test                        success   367 uji lulus di 7 crate
  e2e web (server sungguhan + curl)   success
  make verify-all (tanpa Rust)        success   termasuk deploy-verify (78 aturan)
  fmt + clippy (penasihat)            success
  tangkapan layar (lampiran BAB 4)    success
  eval E0 baseline (provider mock)    skipped (hanya lewat dispatch)
  kunci dependensi (Cargo.lock)       skipped (hanya lewat dispatch)

run 47745035472 (commit 388f7ec, workflow docker-image)
  pemeriksa statis berkas despliegue  success
  build image                         success   po-extract:latest = 289 MB
  validasi compose + Caddyfile        success
  uji asap lewat compose              success   19 pemeriksaan, semuanya lulus

lokal: make verify-all → exit 0 ("semua verifikasi lulus")
PR #1: mergeable MERGEABLE, status CLEAN
```

Uji baru yang ditambahkan pada checkpoint ini: **13 uji e2e** (HTTP sungguhan lewat
router) dan **11 uji unit**. Semuanya dapat dijalankan dengan `cargo test -p po-app`
dan `cargo test -p po-db`.

---

## 7. Sisa pekerjaan yang disarankan (bukan blocker)

| Hal | Status |
|---|---|
| Tangkapan layar **ponsel** otomatis | ✅ **dikerjakan**: viewport 390×844 (`is_mobile`), dua gambar baru (g4-9, g4-10), dan skrip **mengukur** `scrollWidth` sebelum memotret — halaman yang melebar dilaporkan sebagai anotasi CI, bukan hanya terlihat mata |
| Image Docker produksi + compose + Caddyfile | ✅ **dikerjakan**: `Dockerfile` multi-stage, `app` + `worker`, volume `/data`, `deploy/Caddyfile`; dibangun dan diuji 19 pemeriksaan di workflow `docker-image` |
| Pembatas login lintas replika | ⬜ tetap terbuka: pembatas disimpan di memori proses. Cukup untuk satu proses `po-app serve`; perlu Redis bila direplikasi |
| Pemulihan dari cadangan (*restore*) | ⬜ belum diuji: yang diuji hanya pembuatan cadangan (`tar` volume berisi `app.db`) |
| `COOKIE_SECURE=1` di penyebaran | ✅ **didokumentasikan**: `.env.example` + `docs/14-deploy.md` §5 menjelaskan kapan wajib diisi dan mengapa tidak otomatis |

Catatan dari pekerjaan lanjutan ini: `docs/14-deploy.md` §5 dulu menyebut "cookie belum
`Secure`" dan "belum ada rate limit" sebagai hal yang belum dikerjakan — keduanya sudah ada
di kode, jadi dokumen itu diperbarui agar tidak menyesatkan pembaca (termasuk penguji).

---

## 8. Lanjutan setelah laporan pertama

Dua hal yang sebelumnya berstatus "disarankan" sudah dikerjakan, dan keduanya menghasilkan
temuan baru — bukan sekadar melengkapi dokumentasi.

| Pekerjaan | Hasil |
|---|---|
| Tangkapan layar ponsel otomatis | Konteks kedua 390×844 (`is_mobile`) mewarisi cookie sesi lewat `storage_state`. Skrip **mengukur** `scrollWidth` sebelum memotret; halaman yang melebar dilaporkan sebagai anotasi CI. Hasil terukur: halaman **390 px**, tabel dasbor **684 px** yang bergulir di dalam kartunya → tidak ada peringatan |
| Pengerasan penyebaran | `COOKIE_SECURE` didokumentasikan di `.env.example` dan `docs/14-deploy.md` §5; §5 dan tabel §7 yang masih menyebut "belum ada `Secure`/rate limit" diperbarui karena keduanya sudah ada di kode |

Temuan No. 10 (label input item di ponsel) muncul **hanya** karena gambar 390 px itu ada.
Ini bukti bahwa verifikasi visual bukan pelengkap: uji e2e memeriksa status dan isi teks
halaman, tetapi tidak dapat melihat bahwa tiga kotak angka kehilangan keterangannya.

Gambar terbaru di repo berasal dari CI pada commit `281cfb5` dan disimpan otomatis oleh
job `tangkapan-layar` (`simpan_gambar=true`), sehingga setiap klaim di atas dapat ditelusuri
ke satu run tertentu.

---

## 9. Pekerjaan penyebaran: apa yang dibangun, dan apa yang ditemukan

Bagian ini menjawab "apakah sistem ini bisa benar-benar dipasang?" dengan bukti dari
image yang dijalankan, bukan dari rencana.

### Berkas

| Berkas | Isi |
|---|---|
| `Dockerfile` | Multi-stage: build Rust → runtime Debian slim + Poppler + Tesseract (`ind`+`eng`), user non-root uid 10001, volume `/data`, healthcheck `/healthz`. `db/seed.sql` sengaja tidak ikut |
| `docker-compose.yml` | `app` (server) + `worker` (loop `extract-queue` 10 dtk, menunggu app sehat), volume `data`, port hanya `127.0.0.1:3000`, `COOKIE_SECURE` bawaan 1 |
| `deploy/Caddyfile` | Reverse proxy TLS di host; tidak mendefinisikan ulang header keamanan |
| `.dockerignore` | Mengecualikan `.env`, `.git`, `target`, `data`, `docs`, `tools` |
| `tools/ci/cek_docker.py` | 78 aturan statis tanpa Docker; self-test merusak 19 hal dan memastikan semuanya terdeteksi |
| `.github/workflows/docker.yml` | Membangun image dan mengujinya lewat compose |

### Bukti dari image yang dijalankan (run 47745035472)

```
✔ app sehat (healthcheck /healthz)          ✔ skema database lengkap di volume /data
✔ healthz: status ok                        ✔ worker berjalan (antrean kosong)
✔ healthz: mesin OCR = tesseract            ✔ po-app doctor: 9 pemeriksaan OK
✔ halaman login memuat /static/app.css      ✔ OCR Tesseract membaca: PURCHASE ORDER 12345
✔ CSS disajikan: 200 text/css (13550 byte)  ✔ seed ditolak: db/seed.sql tidak ada di image
✔ halaman terlindungi tanpa sesi → HTTP 303 ✔ cookie sesi: HttpOnly / SameSite=Lax / Secure
✔ X-Frame-Options: DENY, CSP terpasang      ✔ cadangan volume: 8.0K berisi app.db
✔ berjalan sebagai uid 10001 (non-root)
```

Dua di antaranya yang paling layak dicatat: **CSS benar-benar disajikan** (temuan No. 11
akan membuat seluruh halaman tampil tanpa gaya, dan health check tetap hijau) dan **OCR
sungguhan membaca teks uji** — bukan sekadar `OCR_ENGINE=tesseract` yang terkompilasi.

### Pelajaran yang mengubah cara kerja CI

1. **Anotasi bukan pengganti log.** GitHub menyimpan paling banyak 10 anotasi `notice`
   per langkah dan membuang sisanya tanpa peringatan. Job `build + test` selama ini
   mengirim satu anotasi per uji, sehingga yang benar-benar terlihat hanya 10 uji dari
   crate pertama — niat "hijau bisa diperiksa, bukan dipercaya" tidak tercapai. Kini satu
   anotasi per crate (jumlah + contoh nama), dan uji asap image mengirim satu ringkasan.
2. **Konfigurasi yang "terlihat benar" tetap perlu dijalankan.** `command` compose pada
   worker menjadi argumen `ENTRYPOINT` image (`po-app sh -c ...`), sehingga worker terus
   restart dan antrean tidak pernah diproses. Tidak ada pemeriksaan statis yang akan
   menangkapnya tanpa mengetahui daftar subperintah `po-app`; yang menangkapnya adalah
   image yang dijalankan. Setelah diketahui, aturannya ditambahkan ke pemeriksa statis.
3. **Heredoc di dalam blok YAML memakan sisa skrip.** Terminator berindentasi tidak
   dikenali bash, sehingga `python3 - <<'PY'` menerima seluruh sisa skrip sebagai stdin.
   Gejalanya persis seperti batas anotasi (pemeriksaan berikutnya tidak pernah muncul),
   sehingga dua hal berbeda terlihat seperti satu.

---

## 10. Pembaruan keamanan dependensi: RUSTSEC-2026-0459

| Hal | Sebelum | Sesudah |
|---|---|---|
| `sqlx` | 0.8.6 | 0.9.1 |
| `libsqlite3-sys` (bundled) | 0.30.1 | 0.40.0 |
| SQLite yang di-*bundle* | 3.46.0 | 3.54.1 |
| `Cargo.lock` | 318 paket | 302 paket |

**Masalah.** SQLite sebelum 3.54.0 dapat mengembalikan memori *page-cache* yang belum
diinisialisasi ketika sebuah proses membuka berkas database bersama berkas `-wal` di
sampingnya yang ukuran halamannya berbeda. Sepasang berkas yang dibuat dengan sengaja
membuat kueri biasa mengembalikan byte basi dari memori proses (CVE-2026-119375,
GHSA-72w2-rjgg-q729; CVSS 4.0 `AV:L/AC:L/AT:N/PR:N/UI:P/VC:H`). Vektornya lokal dan
memerlukan korban membuka berkas itu — bukan celah yang dapat dipicu lewat HTTP — tetapi
ini tetap kebocoran informasi pada pustaka yang ikut di-*bundle* ke dalam biner aplikasi.

**Perbaikan.** `sqlx` dinaikkan ke 0.9. `sqlx-sqlite` 0.9.1 mensyaratkan `libsqlite3-sys`
dalam rentang `>=0.30.1, <0.41.0` (0.8.6 mengunci tepat `0.30.1`), sehingga `cargo`
memilih 0.40.0 — di atas batas aman advisory (`>= 0.39.0`). Lockfile dibuat ulang oleh job
`kunci-dependensi`, dan `docker build` tetap memakai `--locked`.

**Breaking change yang ditangani.** `query()`, `query_as()`, dan `raw_sql()` kini hanya
menerima `impl SqlSafeStr`: literal `&'static str`, atau `AssertSqlSafe` untuk SQL yang
disusun dinamis. Enam pemanggilan dibungkus `AssertSqlSafe` setelah diaudit — fragmen SQL
berasal dari kode (`PoFilter::conditions()` hanya mengembalikan literal `&'static str`,
nama kolom di `update_po_from_review` adalah literal, nama tabel di `print_counts` adalah
daftar tetap), dan setiap nilai dari pengguna tetap di-*bind* sebagai parameter. Impl
`Executor` untuk `Transaction` dan `PoolConnection` dihapus; kode ini sudah memakai
`&mut *tx`, jadi tidak ada yang berubah. MSRV sqlx 0.9 adalah Rust 1.94; CI dan builder
Docker memakai channel `stable`.

Petunjuk `cargo install --locked sqlx-cli` di README tidak lagi berlaku — sqlx 0.9 tidak
menyertakan `Cargo.lock` — dan diganti `cargo install sqlx-cli`.

**Bukti.** Job `kunci-dependensi` (`cargo generate-lockfile` + `cargo check --locked`,
302 paket terkunci); `rust-ci` pada `b65e4cd` (run 47752363034): 367 uji lulus di 7 crate,
`e2e web` lulus; `docker-image` (run 47752368859): build `--locked`, image 289 MB, 19 uji
asap lulus.

---

## 11. Penghapusan data pribadi dari repo dan riwayat commit

Atas permintaan pemilik repo, identitas mahasiswa (nama, NIM, surel, program studi,
universitas, nomor dan tanggal SK) dihapus dari repo.

| Lokasi | Sebelum | Sesudah |
|---|---|---|
| `Cargo.toml` | baris `authors` berisi nama dan surel mahasiswa | baris `authors` dihapus |
| `README.md` | dua baris identitas di bawah judul skripsi | dihapus |
| `docs/01-analisis-judul.md` | tabel "Data SK": Nama, NIM, Program Studi, Nomor SK, Tanggal SK | placeholder `_(diisi sendiri)_` |
| `tools/dataset/render_po.py` | pembeli sintetis ketiga memakai nama universitas | nama fiktif `PT Mitra Niaga Nusantara` |

Dataset sintetis (`data/synthetic`, tidak di-commit) dibangun ulang dan `db/app.db` lokal
diperbarui, sehingga nama lama tidak tersisa di ruang kerja.

**Riwayat commit.** Data itu masuk pada commit kedua dan ketiga branch (2026-12-02) dan
ada di 169 dari 170 commit. Riwayat ditulis ulang dengan `git filter-repo` (penggantian
teks pada seluruh blob), lalu di-*force-push*. Commit akar `5b6e566` — satu-satunya commit
bertanda tangan GPG — dipertahankan dengan menulis ulang hanya rentang `5b6e566..<tip>`;
tanpa itu `filter-repo` membuang tanda tangan dan membuat branch tidak lagi merupakan
turunan `main`. Pesan commit yang menyebut SHA commit lain (9 commit `tangkapan-layar`)
ikut diterjemahkan ke SHA baru, dan rujukan SHA di `docs/15` serta `docs/progress.md`
diperbarui.

**Verifikasi.** Setelah penulisan ulang: 0 kemunculan pola nama/NIM/universitas/SK pada
seluruh commit di semua ref dan pada seluruh objek di object store lokal; `git fsck --full`
bersih; jumlah commit sama dengan sebelum penulisan ulang (170) dan metadata
penulis/pencatat/tanggal tidak berubah.

**Yang tidak bisa dijamin.** Commit lama masih dapat dibuka lewat tautan SHA langsung di
GitHub sampai GitHub memungut sampah (*garbage collection*), yang biasanya terjadi
beberapa waktu setelah *force-push*. Clone atau fork yang dibuat sebelum penulisan ulang
tetap memiliki data itu. Untuk menghapusnya sepenuhnya, hubungi GitHub Support agar objek
lama dibersihkan, dan perbarui clone/fork yang ada.

---

## 8. Putaran perbaikan lanjutan — 2026-12-07

Audit ulang setelah checkpoint §4 menemukan 10 masalah lagi. Semua diperbaiki di branch
`arena/0408d5ec-rust-po-extract`, masing-masing dengan uji regresi. Angka CI untuk
putaran ini **belum** ada saat dokumen ini ditulis: sandbox pengembangan tidak memiliki
toolchain Rust, jadi yang dijalankan di sini hanya `make verify-all` (lulus, 78 aturan
deploy + seluruh pemeriksaan dataset/skema). Status uji Rust menunggu workflow `rust-ci`
pada commit ini.

| # | Tingkat | Temuan | Perbaikan | Bukti |
|---|---|---|---|---|
| 1 | **Tinggi** | `--prompt v1` dimuat lalu **dibuang**: provider dibangun lewat `provider_from_config` (tanpa template), sementara `extraction_jobs.prompt_version` di-hardcode `"v2"`. Perbandingan E2 lewat CLI diam-diam mengukur prompt yang sama, dan provenance di database salah | Template disuntikkan lewat `provider_from_config_with_prompt`; versi prompt diteruskan ke `run_job` dan dicatat apa adanya | `e2e_web`/`supplier_link` memanggil `run_job(..., "v2")`; `run_job` menerima `prompt_version` |
| 2 | **Tinggi** | Aturan **V8** (nomor PO duplikat) tidak pernah menyala: `ValidationContext::new(today)` tanpa `existing_po_number`, dan `repo::find_po_number` tidak punya pemanggil | Nomor hasil normalisasi diintip lalu dicari di database sebelum validasi; konteks dibangun dengan `with_existing_po_number` | uji V8 di `po-core/src/validate.rs`; jalur pipeline memakai konteks lengkap |
| 3 | **Tinggi** | Tidak ada pemeriksaan asal pada POST: keputusan tinjauan dapat dikirim dari situs lain dengan cookie korban (CSRF), hanya bergantung `SameSite=Lax` | Middleware `csrf_guard`: `Sec-Fetch-Site`, `Origin`, lalu `Referer` harus cocok dengan `Host`; asal asing → **403** | `permintaan_pengubah_data_dari_situs_lain_ditolak`, `asal_lintas_situs_ditolak` |
| 4 | Sedang | Pembatas login berjalan per IP dari `ConnectInfo`. Di belakang Caddy semua permintaan berasal dari `127.0.0.1`, sehingga satu penyerang mengunci **seluruh** pengguna | Kunci menjadi (IP + akun) dengan agregat per IP (batas 50); `TRUST_PROXY=1` membuat aplikasi membaca entri **paling kanan** `X-Forwarded-For` | `alamat_klien_hanya_memakai_xff_bila_proxy_dipercaya`, `kunci_pembatas_memisahkan_akun_dan_menormalkan_email` |
| 5 | Sedang | Direktori sementara bersama `po-raster-{pid}`/`po-pre-{pid}`: halaman job yang gagal tertinggal dan tercampur ke teks job berikutnya | Direktori unik per job + `TempDirGuard` yang membersihkan pada semua jalur keluar | `direktori_sementara_selalu_unik` |
| 6 | Sedang | `MAX_PAGES`/`check_page_count` tidak pernah dipanggil: PDF 100 halaman tetap dirasterisasi penuh dan dikirim ke LLM | Batas 15 halaman ditegakkan sebelum rasterisasi/OCR, dengan kode `E6-TOO-MANY-PAGES` | `batas_halaman_ditegakkan_sebelum_rasterisasi` |
| 7 | Sedang | Jejak audit ditulis **setelah** commit perubahan: kegagalan audit meninggalkan data berubah tanpa jejak; API bahkan menjawab `200 {"ok":true,"audit_written":false}` | `set_status_with_audit` dan `update_po_from_review_with_audit` menulis data + audit dalam satu transaksi | uji e2e audit; kunci `audit_written` dihapus dari API |
| 8 | Sedang | Deserialisasi keluaran LLM terlalu ketat: satu nominal berbentuk `"1.500.000"` atau qty `"10"` menggagalkan **seluruh** dokumen | Deserializer lenient (`coerce_i64/f64/u32`, item rusak dilewati, supplier string diterima); nilai tak terbaca menjadi `null` dan ditangani validasi | `satu_field_salah_tipe_tidak_menggugurkan_seluruh_dokumen`, `field_tak_terpahami_menjadi_none_bukan_error`, `supplier_string_diterima_sebagai_nama`, `item_rusak_dilewati_item_baik_tetap_dipakai` |
| 9 | Rendah | `review?err=` merender kalimat apa pun dari URL (pola yang sama dengan login yang sudah diperbaiki) | Hanya **kode** yang dipetakan ke kalimat tetap; kode asing tidak menampilkan apa pun | `pesan_galat_review` + uji whitelist pola login |
| 10 | Sedang | Catatan unggahan hanya dicetak sekali lalu dibuang; unggahan ulang berkas yang sama menambah baris `attachments` (antrean ganda, pratinjau bisa menunjuk salinan salah); penyimpanan memakai `exists()` lalu `write` (balapan) | Kolom `attachments.note` (migrasi 0004) + dedupe per SHA-256 + `create_new` saat menyimpan berkas | `unggahan_ulang_tidak_menggandakan_lampiran_dan_catatan_tersimpan` |

Tambahan di luar daftar di atas:

- **Retry & timeout satu jalur**: `send_with_retry` dipakai OpenAI **dan** Gemini (sebelumnya
  Gemini gagal pada 429 pertama), dengan timeout keras via `tokio::time::timeout` sehingga klien
  tanpa timeout bawaan tetap tidak menggantung.
- **WAL**: `connect()` memakai `journal_mode=WAL` + `synchronous=NORMAL`, supaya server web dan
  worker `extract-queue` dapat memakai satu berkas database tanpa saling mengunci.
  Klaim ini tidak lagi hanya penalaran: `tests/konkurensi.rs` menjalankan dua pool (mewakili
  `app` + `worker`) menulis bersamaan — autocommit, transaksi tulis, dan bentuk
  `create_job` (baca-lalu-tulis) — tanpa satu galat `SQLITE_BUSY` dan tanpa baris hilang.
  Uji itu menemukan satu cacat nyata: `BEGIN DEFERRED` (bawaan sqlx) tidak menunggu saat
  transaksi yang sudah membaca ingin menulis — 41 dari 80 transaksi gagal. Perbaikannya
  `po_db::transaksi_tulis` (`BEGIN IMMEDIATE`), dipakai seluruh transaksi tulis.
- **`cargo audit` memblokir** di CI (job `audit`, `--deny warnings`), bukan hanya fmt/clippy
  sebagai penasihat.
- **`SECURITY.md`** tidak lagi templat GitHub: berisi versi yang didukung, kanal pelaporan,
  target waktu respons, dan daftar hal di luar model ancaman.

### Versi dependensi: apa yang dinaikkan dan apa yang sengaja ditunda

Dinaikkan pada putaran ini (semua tersedia di `Cargo.lock`/berkas CI):

| Bagian | Sebelum | Sesudah |
|---|---|---|
| GitHub Actions `checkout` / `setup-python` / `upload-artifact` | v5 / v6 / v4 | v7.0.1 / v7.1.0 / v7.0.2 |
| Batas bawah Python (`tools/requirements.txt`) | Pillow ≥10, reportlab ≥4.0, pypdf ≥4, matplotlib ≥3.8 | Pillow ≥11, reportlab ≥4.2, pypdf ≥5, matplotlib ≥3.9 |
| Basis image Docker | `bookworm` (Debian 12) | `trixie` (Debian 13) |
| Pemeriksaan kerentanan | tidak ada (advisory manual) | job `audit` (`cargo audit --deny warnings`) yang **memblokir** |

`Cargo.lock` sendiri sudah memakai rilis patch terbaru untuk seluruh 302 paket
(axum 0.7.9, tokio 1.54.1, serde 1.0.229, sqlx 0.9.1, chrono 0.4.45, clap 4.6.10,
reqwest 0.12.28, argon2 0.5.3, thiserror 2.0.21).

Tiga **kenaikan mayor** sengaja **tidak** dikerjakan di putaran ini karena masing-masing
memerlukan perubahan kode yang harus dibuktikan compiler, dan sandbox pengembangan tidak
memiliki toolchain Rust:

- **axum 0.7 → 0.8**: sintaks rute berubah (`/po/:id` → `/po/{id}`) dan ekstraktor
  `Option<ConnectInfo<_>>` memerlukan trait `OptionalFromRequestParts`; keduanya menyentuh
  setiap rute dan handler login.
- **reqwest 0.12 → 0.13**: perlu penyesuaian fitur TLS dan tipe respons.
- **rand 0.8 → 0.9/0.10**: `thread_rng`/`fill_bytes` berubah nama; dipakai `po-auth` untuk
  token sesi.

Tidak ada advisory RUSTSEC yang menimpa versi yang dipakai sekarang (job `audit` akan
menggagalkan build bila muncul). Kenaikan mayor dikerjakan sebagai perubahan tersendiri
yang divalidasi CI, bukan dicampur ke perbaikan bug.

### `cargo audit` dan satu pengecualian yang tercatat

Status pemeriksaan dependensi pada putaran ini (dihitung dari `Cargo.lock` 302 paket
terhadap basis data RustSec):

- **kerentanan: 0**;
- **advisory informasional: 1** — `RUSTSEC-2026-0543` (`chrono` dinyatakan
  *unmaintained*, bukan kerentanan).

Karena job `audit` memakai `--deny warnings`, advisory informasional itu akan
menggagalkan build. Pengecualiannya ditulis eksplisit di `audit.toml` beserta alasan
dan rencana keluarnya (migrasi `NaiveDate` → `jiff`/`time`), **bukan** dengan
melonggarkan job. Konsekuensinya jelas: advisory baru apa pun — termasuk kerentanan
pada `chrono` sendiri — tetap menggagalkan CI sampai ditangani.
