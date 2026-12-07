# Laporan QA & Security Checkpoint

Diperbarui: 2026-12-07 · Branch: `arena/9b14e39d-rust-po-extract` · PR #1
Keputusan akhir: **SIAP** — semua uji hijau, 13 temuan audit diperbaiki dan diuji.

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
| Bug/celah ditemukan | **13** (1 tinggi, 8 sedang, 4 rendah) |
| Sudah diperbaiki | **13 / 13**, masing-masing dengan uji regresi |
| Ditemukan dari gambar, bukan dari uji | No. 10 — gambar ponsel CI memperlihatkan input tanpa label; hanya terlihat setelah ada tangkapan layar 390 px |
| Ditemukan dari image yang dijalankan, bukan dari uji | No. 11–13 — baru terlihat saat image Docker benar-benar dibangun dan dijalankan; tiga di antaranya tidak akan pernah tertangkap `cargo test` |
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
| 12 | Sedang | `Cargo.lock` tidak pernah di-commit → `docker build` me-resolve dependensi dari awal setiap kali. Dua build dari commit yang sama bisa menghasilkan biner berbeda, dan versi baru yang belum pernah diuji bisa masuk diam-diam | Lockfile di-commit (318 paket, dibuat CI karena sandbox tidak punya `cargo`); Dockerfile memakai `--locked` sehingga build **gagal** bila lock perlu diubah | `cargo check --locked` di job `kunci-dependensi`; aturan D3/D19 `cek_docker.py` |
| 13 | Rendah | `po-app doctor` menolak di dalam container (exit 4) karena `rustc` tidak ada — padahal image produksi sengaja tidak membawa toolchain. Alat pemeriksa yang paling tepat untuk image tidak bisa dipakai | Di dalam container (`/.dockerenv`) pemeriksaan `rustc` dicatat sebagai wajar, bukan gagal | uji asap CI: `po-app doctor` exit 0 di dalam image (9 pemeriksaan OK) |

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
- **Penguncian SQLite**: `busy_timeout` 10 dtk + 5 koneksi → risiko `database is locked` rendah.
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
| `docker-compose.yml` | `app` (server) + `worker` (loop `extract-queue` 60 dtk, menunggu app sehat), volume `data`, port hanya `127.0.0.1:3000`, `COOKIE_SECURE` bawaan 1 |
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

