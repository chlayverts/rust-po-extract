# Changelog

Semua perubahan penting pada proyek ini dicatat di sini.

Format mengikuti [Keep a Changelog](https://keepachangelog.com/id/1.1.0/), dan penomoran
versi mengikuti [Semantic Versioning](https://semver.org/lang/id/). Selama tahap skripsi,
nomor **minor** dipakai untuk tonggak besar dan **patch** untuk perbaikan yang tidak
mengubah cara pakai.

---

## [Unreleased]

### Security

- **CSP diperketat: `script-src 'none'`.** Sebelumnya `'self' 'unsafe-inline'`, padahal aplikasi
  ini tidak memuat JavaScript sama sekali — `'unsafe-inline'` mencabut pertahanan termurah
  terhadap XSS tanpa memberi manfaat apa pun. Uji `csp_tidak_mengizinkan_sumber_luar` ikut
  diperbarui.
- **HSTS dipasang reverse proxy.** Aplikasi tidak dapat memasangnya dengan jujur (tidak tahu
  apakah diakses lewat HTTPS); `deploy/Caddyfile` kini memasang `Strict-Transport-Security`
  `max-age=31536000` tanpa `includeSubDomains` — subdomain lain mungkin belum ber-HTTPS.
- **Peringatan saat start** bila `COOKIE_SECURE` tidak disetel padahal `BIND_ADDR` bukan loopback
  (`config::peringatan_cookie_secure`). Sebelumnya salah setel ini senyap; `secure_flag()` dan
  peringatan kini membaca satu fungsi yang sama (`auth_mw::secure_aktif`).

### Fixed

- **Angka di dokumentasi kini diperiksa mesin.** `README.md` menulis "**408 uji**" sementara
  `CONTRIBUTING.md` menulis "389 uji saat ini" — dua kalimat yang bertentangan di repo yang
  sama, dan tidak ada satu pun pemeriksaan yang berbunyi. `tools/ci/cek_angka.py` memeriksa
  empat angka yang selama ini hanya dipercaya: jumlah job di `ci.yml`, jumlah anggota
  workspace, jumlah uji, dan ambang cakupan. Di CI angkanya dibandingkan dengan log
  `cargo test` yang baru saja dijalankan (`test result: ok. N passed`), dan ketidakcocokan
  muncul sebagai anotasi `::error::` — bukan hanya di log.
  Angka yang **tidak** dapat diverifikasi di sini (jumlah check wajib di ruleset, hanya
  terbaca lewat API oleh pemilik repo) sengaja tidak diklaim dapat diverifikasi.

### Fixed

- **`docs/14` mengoreksi klaim `docker pull` GHCR.** Paket yang didorong memakai
  `GITHUB_TOKEN` lahir **privat**, sehingga perintah pull di dokumen itu gagal
  (`unauthorized`) sampai pemilik repo mengubah visibilitasnya di *Package settings*. Dokumen
  kini menyebut langkah itu beserta cara membuktikannya sendiri (`docker logout` lalu pull
  tanpa kredensial). Klaim "image bisa ditarik" tanpa catatan visibilitas adalah klaim yang
  benar di kertas dan salah di VPS.

### Fixed

- **Pembatas login tidak lagi bisa dipakai untuk menghabiskan memori atau CPU.** Kuncinya
  adalah `ip|email`, keduanya dari permintaan, jadi jumlah dan panjangnya ditentukan
  penyerang. Tiga perbaikan:
  1. peta dibatasi keras **8.192** kunci; bila masih penuh setelah entri kedaluwarsa dibuang,
     yang dibuang adalah kegagalan **terlama** (blokir terbaru bertahan);
  2. penyapuan berjalan sekali per **512** sisipan, bukan setiap kali `len()` melewati ambang —
     dulu, begitu peta penuh entri hidup, seluruh peta dipindai pada *setiap* percobaan login
     (O(n) per permintaan yang justru bisa dipicu penyerang);
  3. email dipotong di **120 karakter** saat membentuk kunci: `maxlength` di formulir hanya
     berlaku di peramban, sedangkan kunci disimpan 15 menit di memori — satu permintaan dengan
     email 100 KB dulu meninggalkan kunci 100 KB.

- **Langkah pemasangan Poppler di CI tidak lagi gagal karena cermin apt.** `sudo apt-get
  update && install poppler-utils` dijalankan apa adanya di enam job; tiga kali sesi ini langkah
  itu gagal sementara (bukan karena kode) dan menahan PR karena ia bagian dari check wajib —
  `e2e web`, `cakupan uji`, lalu `build + test` & `tangkapan layar` sekaligus. Sekarang: lewati
  bila `pdftoppm` sudah ada di image runner, coba **pasang tanpa `update`** lebih dulu (kalau
  yang bermasalah hanya indeks paket), baru menyegarkan indeks, dengan `Acquire::Retries=3` dan
  lima percobaan berjeda sebelum menyerah.

- **Transaksi tulis memakai `BEGIN IMMEDIATE`** (`po_db::transaksi_tulis`). Uji konkurensi
  menemukan cacat nyata: `pool.begin()` memakai `BEGIN DEFERRED`, dan transaksi yang sudah
  membaca lalu ingin menulis harus naik dari snapshot baca ke kunci tulis — di titik itu SQLite
  mengembalikan `SQLITE_BUSY` **seketika**, tanpa menunggu `busy_timeout`. Diukur: **41 dari 80**
  transaksi berbentuk `create_job` gagal saat `app` dan `worker` menyimpan bersamaan. Dengan
  `BEGIN IMMEDIATE` kunci tulis diambil di awal, penulis kedua menunggu (sampai 10 detik), dan
  hasil ukurnya 0 galat.

- **Berkas yang ditolak precheck dipungut worker selamanya.** Penolakan E6 (PDF terenkripsi,
  berkas kosong, jenis tidak dikenal) terjadi **sebelum** job dibuat, sedangkan antrean mencari
  "lampiran tanpa job" — jadi berkas yang sama masuk antrean setiap 10 detik, tanpa akhir dan
  tanpa jejak di database. Job kini dicatat lebih dulu, sehingga penolakan pun terlihat,
  terdokumentasi, dan tidak diulang.

- **README menyalahi kenyataan di enam tempat**: jumlah uji, jumlah job CI, angka cakupan +
  "ambang belum ditetapkan" (padahal 71,5 % memblokir sejak 0.2.0), CSP yang disebut lebih ketat
  dari aslinya, Leptos 0.6 (aslinya 0.8), dan daftar dokumen 00–17 (aslinya 00–20).
- **Resep cadangan di README bisa kehilangan data.** `docker compose cp app:/data/app.db`
  hanya menyalin berkas utama, padahal database berjalan dalam WAL — commit terakhir bisa masih
  berada di `app.db-wal`. Diganti: hentikan penulis, lalu `tar` **seluruh volume**.

### Fixed

- **Penyebab merah di GHCR diketahui: bukan izin, melainkan tag yang tidak pernah dibuat.**
  Anotasi dari run `d6fd3a0` (efek PR #55) berbunyi
  `docker push sha-d6fd3a0: tag does not exist` — langkah publikasi membuat tag `sha-…`
  di sisi remote tanpa pernah membuatnya di sisi lokal. Kesalahan itu **diperkenalkan oleh
  PR #55 sendiri**, dan justru tertangkap karena PR itu menambahkan diagnostik.
  Bukti tambahan dari run yang sama: `latest` berhasil didorong, jadi `GITHUB_TOKEN`
  memang berwenang menulis paket dan dugaan "Workflow permissions read-only" **tidak**
  benar untuk repo ini. Kegagalan pertama (#33, `6f660f7`) tetap tidak dapat dijelaskan
  karena tidak ada anotasi saat itu; yang bisa dipastikan sekarang: jalur publikasinya
  benar. Kedua tag dibuat lebih dulu, lalu didorong, dan setiap kegagalan menyebut tag
  mana yang gagal beserta tiga baris terakhir keluaran `docker`.

### Added

- **Paket skill ECC untuk agen** (`.claude/skills/ecc/`, 5 skill, MIT, upstream
  `affaan-m/ECC` commit `88e768f`). Mengisi celah yang tidak dibahas paket engineering:
  `rust-patterns`, `rust-testing`, `redis-patterns` (pembatas login), `verification-loop`,
  `conventional-commit-review`. Diambil verbatim; `README.md` di folder itu mencatat
  alasan pemilihan, yang sengaja **tidak** diambil (`docker-patterns` — sudah dijaga
  `cek_docker.py`), dan lima aturan repo yang mengalahkan isi skill. `AGENTS.md`
  ditautkan ke sana supaya agen berikutnya tahu urutannya: berkas repo menang.
### Added

- **Uji pembatas login terhadap Redis sungguhan** (`crates/po-app/tests/redis_sungguhan.rs`).
  Uji unit sudah membuktikan klien RESP berbicara protokol dengan benar lewat server palsu,
  tetapi server palsu tidak membuktikan perilaku Redis: apakah `PEXPIRE` benar-benar
  menghapus kunci dan apakah dua instance benar-benar berbagi hitungan. Job `build + test`
  kini menyalakan layanan `redis:7-alpine`, dan uji itu memverifikasi:
  (a) dua `Pembatas` berbagi hitungan dan blokir, (b) kunci kedaluwarsa sendiri setelah
  jendela 2 detik, (c) Redis yang tidak dapat dijangkau jatuh ke memori dengan penghitung
  galat naik. Tanpa `PO_TEST_REDIS_URL`, uji melewati diri sendiri dengan pesan jelas.
### Added

- **Publikasi image ke GHCR kini menjelaskan kegagalannya.** Job `docker-image` di `main`
  sempat merah (`6f660f7`) pada langkah "Publikasikan image ke GHCR" dengan `exit code 1`
  **tanpa satu pun pesan**: `docker` menulis galatnya ke stderr, dan stderr hanya hidup di
  log job. Sekarang setiap langkah menangkap keluarannya dan meneruskannya sebagai
  `::error::` (beserta daftar image yang ada di runner dan petunjuk setelan izin), sehingga
  penyebabnya terbaca dari halaman job tanpa membuka log. Catatan jujur: penyebab pastinya
  belum diketahui saat tulisan ini dibuat — yang diperbaiki adalah **keterbacaannya**,
  bukan dugaannya.
- `docs/14` mendapat bagian "Image di GHCR": tag yang dipublikasikan, cara `docker pull`,
  dan setelan *Workflow permissions* yang diperlukan.

- **`tools/ci/cek_pagar.py` — pemeriksa pagar kode Markdown.** PR #49 menyisipkan paragraf
  di tengah blok kode `bash` di `docs/14`; dokumennya tetap "seimbang" (jumlah pagar genap)
  sehingga tidak ada yang mengeluh, padahal `sudo systemctl reload caddy` berubah menjadi
  teks dan paragraf penjelasan menjadi perintah shell. Pemeriksa ini menelusuri pagar
  menurut aturan CommonMark (penutup harus sepanjang atau lebih panjang, tanpa info string),
  jadi blok yang tidak ditutup, **pagar bersarang**, dan bahasa yang salah ketik ketahuan.
  132 blok di 43 dokumen diperiksa; `--self-test` merusak dokumen dengan 4 cara dan
  memastikan setiap kerusakan tertangkap. Ikut `make verify-all` lewat `make dokumen`.
  Direktori alat bertitik (`.claude/`, `.github/`) sengaja dilewati: isinya bukan dokumen
  yang dibaca pengguna repo.

- **Pembatas login lintas replika di Redis (`REDIS_URL`).** Sebelumnya `LoginLimiter` hanya
  hidup di memori proses: dua replika berarti jatah percobaan login berlipat dua, dan
  `docker restart` mengosongkan hitungan sehingga penyerang cukup menunggu deploy. Sekarang
  hitungan disimpan di Redis (`INCR` + `PEXPIRE`, kunci diringkas FNV-64), dan
  `docker-compose.yml` menyediakan layanan `redis` tanpa port terbuka dengan
  `appendonly yes` serta `maxmemory 64mb`/`allkeys-lru`.
  - Klien RESP ditulis sendiri (~150 baris) karena kebutuhannya hanya empat perintah;
    menambah `redis` + `connection-manager` berarti belasan crate baru untuk lockfile yang
    auditnya harus dijaga. `rediss://` (TLS) ditolak dengan pesan, bukan diam-diam tanpa TLS.
  - **Redis mati ≠ login terbuka**: setiap galat jatuh ke catatan memori proses dan
    menaikkan `po_login_pembatas_galat_total` — perlindungan melemah terlihat, bukan hilang
    diam-diam. Uji `redis_mati_jatuh_ke_memori_dan_tercatat` membuktikannya.
  - Kunci Redis diringkas (16 heksadesimal) supaya email 100 KB tidak menjadi kunci 100 KB.
  - `/metrics`: baris baru `po_login_pembatas_mode{mode="memori|redis"}` dan
    `po_login_pembatas_galat_total`; gauge `po_login_pembatas_kunci` **tidak** dilaporkan di
    mode Redis (melaporkan 0 akan berbohong — hitungannya bukan milik proses ini).
- **`docs/14` diperbaiki**: blok kode `sudo cp ... / sudo systemctl reload caddy` sempat
  terpotong oleh sisipan PR #49 sehingga teks penjelasan berada di dalam pagar kode.

- **`deploy/Caddyfile` menutup `/metrics` untuk jaringan luar.** Sebelum ini, dokumen menyuruh
  "batasi di reverse proxy" tetapi tidak ada satu baris konfigurasi pun yang melakukannya —
  klaim tanpa berkas. Sekarang ada matcher `@metrik_luar` (`path /metrics` + `not remote_ip
  127.0.0.1/32 ::1/128 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16`) yang membalas `403`.
  Diperiksa `tools/ci/cek_docker.py` (P4) dan **diuji mutasinya**: menghapus baris `not
  remote_ip` membuat self-test gagal — jadi aturannya tidak bisa hilang diam-diam.

- **`make eval-siap` / `make eval-kesepakatan`** (`tools/eval/cek_ground_truth.py`). Ground
  truth yang salah akan tampil sebagai mesin yang buruk: `total_amount` berupa float, tanggal
  `02/11/2026`, atau `confidence` yang ikut tersalin dari keluaran sistem semuanya tetap "JSON
  sah", jadi pemeriksaan *parse* tidak menangkapnya. Pemeriksa ini menolak ketiganya, memeriksa
  `po_number` unik antar dokumen, kategori & anotator di `notes.md`, lalu melaporkan kesiapan
  E1–E4 (jumlah dokumen vs sasaran 30, pasangan anotasi, kunci API, dataset sintetis).
  `--kesepakatan` menghitung persentase kesepakatan **dan Cohen's kappa** untuk pasangan
  `expected.json` + `expected.<inisial>.json` — aturan "5 dokumen dianotasi dua orang" di
  `docs/06` §1 kini bisa dijalankan, bukan hanya ditulis.
  Self-test-nya masuk `make verify-all`; pemeriksaan dokumennya sendiri tidak, karena
  `data/ground_truth/` berisi data komersial yang tidak di-commit.

- **`GET /metrics`** — eksposisi teks format Prometheus: jumlah permintaan per kelas status
  (`2xx`…`5xx`, tanpa kode per rute agar kardinalitasnya terkendali), umur proses, jumlah
  percobaan login yang diblokir, dan ukuran peta pembatas login (gauge terakhir itulah
  satu-satunya cara melihat kebocoran memori pembatas sebelum prosesnya mati). Isinya dijaga
  agar hanya berisi angka — tidak ada jalur, email, atau ID.
- **`x-request-id` di setiap jawaban** — penanda per permintaan yang juga ditulis ke log.
  Tanpa ini, satu halaman galat yang dilaporkan operator tidak bisa dicocokkan dengan baris
  log mana pun karena semuanya terlihat sama. Middleware metrik dipasang **paling luar**,
  sehingga jawaban yang ditolak middleware CSRF/sesi dan galat Axum ikut terhitung — metrik
  yang hanya menghitung permintaan berhasil akan tampak sehat tepat saat sistem bermasalah.

- **Uji in-process untuk jalur socket `web/server.rs`.** Uji web lain memakai
  `tower::oneshot` — tidak ada socket yang dibuka, jadi tiga hal di `server.rs` tidak pernah
  dijalankan siapa pun: pengikatan alamat (`BIND_ADDR`), penyediaan `ConnectInfo`, dan
  `with_graceful_shutdown`. Yang kedua paling berbahaya: tanpa `ConnectInfo`, pembatas login
  jatuh ke penanda `"lokal"` dan memperlakukan semua klien sebagai satu sumber — satu
  penyerang lalu mengunci seluruh kantor, tanpa satu uji pun merah.
  `serve` dipecah menjadi `alamat_bind` + `sajikan(listener, app, mati)`, sehingga uji bisa
  menentukan sendiri kapan server berhenti (Ctrl+C tidak bisa dikirim ke satu tugas saja).
  Tiga uji baru: pesan galat `BIND_ADDR`, bentuk alamat yang sah, dan uji socket sungguhan
  yang membuktikan `ConnectInfo` terisi IP peer serta port benar-benar tertutup setelah
  penghentian rapi.

- **`#![forbid(unsafe_code)]` di 9 akar crate** — setiap `src/lib.rs`, `src/main.rs`, dan
  `src/bin/*.rs` di 7 crate workspace. Atribut di `lib.rs` tidak melindungi biner, dan crate
  baru tidak mewarisi apa pun; karena itu ada penjaga `make atribut-crate`
  (`tools/ci/cek_atribut.py` + self-test) yang membaca daftar `members` dari `Cargo.toml`,
  sehingga crate yang ditambahkan belakangan ikut diperiksa sejak commit pertama.

- **`gerbang kualitas (wajib)`**: satu check yang mewakili `aksesibilitas (axe-core)` dan
  `kinerja p50/p95 (inti domain)`. Ia memeriksa `needs.*.result` dan menolak apa pun selain
  `success` — termasuk job `skipped`, yang oleh GitHub dianggap lulus saat dipakai sebagai
  required check. Sejak 2026-12-10 ia juga **check wajib ke-8** di ruleset `proteksi-main`,
  sehingga aksesibilitas dan kinerja benar-benar memblokir penggabungan PR.
- **Anggaran kinerja dibuktikan menggigit**: job kinerja menjalankan harness dengan anggaran
  negatif dan memastikan keluarannya kode 1. Sebelumnya ambang p95 hanya berupa komentar —
  tidak ada yang menjaga angka itu tetap bermakna.

- **Fixture bentuk respons penyedia nyata** (`crates/po-llm/tests/fixtures/`). Semua uji
  `po-llm` sebelumnya memakai JSON yang kita tulis sendiri dari bentuk yang kita kira; kalau
  OpenAI menambah medan atau Gemini mengirim `promptFeedback` alih-alih `candidates`, semuanya
  tetap hijau dan kegagalan baru muncul di server. Fixture kini disalin dari bentuk respons
  dokumentasi resmi — termasuk medan yang **tidak** kita pakai, karena itulah yang berubah
  lebih dulu — dan uji HTTP lokal (tanpa jaringan luar, tanpa kunci API) membuktikan kebijakan
  retry: kuota habis tidak diulang, 429 sementara diulang, 4xx diteruskan apa adanya.
- Dua jenis kegagalan kini punya nama sendiri: `LlmError::Quota` (kuota habis — percobaan ulang
  tidak menolong) dan `LlmError::Refused` (model/filter menolak menjawab, beserta alasannya).

### Fixed

- **Kuota habis tidak lagi dicoba ulang.** 429 dengan `insufficient_quota`/billing selalu dicoba
  ulang 3 kali dengan tidur 1+2+4 detik — tujuh detik per berkas, untuk kegagalan yang pasti
  berulang, sementara berkas lain di antrean menunggu.
- **Penolakan model tidak lagi tampil sebagai "jawaban kosong".** OpenAI mengirim `content: null`
  + `refusal: "…"`; Gemini mengirim `promptFeedback.blockReason` atau `finishReason` tanpa
  `parts`. Sebelumnya semuanya menjadi `LlmError::Empty`, yang membuat operator menyimpulkan
  promptnya rusak padahal penyedia yang menolak. Sekarang alasannya ikut disebut.
- **Galat LLM yang pasti terulang tidak lagi dijadwalkan ulang.** Pipeline dulu menganggap
  semua galat LLM transien, sehingga API key salah, kuota habis, atau penolakan filter dicoba
  ulang sampai batas percobaan. Kini `LlmError::boleh_ulang()` memisahkan gangguan sesaat
  (`RateLimited`, `Network`) dari kegagalan yang hanya berubah bila operator bertindak.
- Jalur teks dan gambar Gemini memakai **satu** fungsi parsing (`parse_gemini_response`);
  sebelumnya dua salinan, dan salinan selalu menyimpang.

- **Uji konkurensi dua penulis** (`crates/po-db/tests/konkurensi.rs`). Klaim arsitektur — "WAL +
  `busy_timeout` 10 detik membuat `app` dan `worker` bisa menulis ke satu file SQLite" — selama
  ini hanya penalaran; tidak satu pun uji menjalankan dua penulis bersamaan. Empat skenario diuji
  dengan dua pool terpisah (SQLite mengunci di tingkat berkas, bukan proses): penulisan
  autocommit, transaksi tulis, transaksi **baca-lalu-tulis** (bentuk `repo::create_job`, yang
  paling rawan karena harus naik dari snapshot baca ke kunci tulis), dan pembaca yang tetap
  berjalan saat penulis aktif. Tidak ada `SQLITE_BUSY`, tidak ada baris hilang atau transaksi
  setengah jadi.

- **Job ekstraksi yang gagal kini dicoba ulang.** Sebelumnya kegagalan bersifat final:
  `pending_uploads` hanya memilih lampiran yang belum punya job, dan `finish_job(..., 'failed')`
  membuat job permanen. Kegagalan sesaat — LLM menjawab 503 setelah retry internalnya habis —
  berarti berkas itu tidak akan pernah diproses lagi. Sekarang `finish_job_gagal` menjadwalkan
  percobaan ulang (`extraction_jobs.next_attempt_at`, migrasi 0005) dengan jeda 30 detik lalu
  2 menit, berhenti setelah tiga kegagalan, dan **hanya** untuk kegagalan yang layak diulang:
  PDF terenkripsi, teks OCR terlalu pendek, dan keluaran model yang tidak sesuai skema tidak
  diulang otomatis.
- **`po-app retry-failed`** — memberi satu kesempatan lagi atas keputusan final, misalnya
  setelah API key diperbaiki. Satu permintaan = satu percobaan, supaya berkas yang tidak bisa
  diproses tidak memutar antrean selamanya. Dasbor kini menyebut perintah ini, bukan hanya
  "periksa log pipeline".
- Uji: lima uji repo untuk kebijakan (jeda, batas tiga, kegagalan permanen, kesempatan manual,
  job terakhir yang menentukan) dan satu uji CLI yang menjalankan alur lengkap dengan biner
  sungguhan: ditolak → tercatat → `retry-failed` → dicoba sekali → berhenti.

- **`deploy/backup.sh` + `deploy/restore.sh`** — cadangan aman-WAL dan pemulihannya.
  Database berjalan dalam mode WAL, jadi menyalin `app.db` saja bisa kehilangan commit
  terakhir sambil tetap terlihat berhasil; skrip menghentikan penulis dulu, menyalin
  **seluruh** volume, memverifikasi isi arsip, lalu menghidupkan layanan lagi lewat `trap`.
  Rotasi menyimpan 7 arsip terbaru (dapat diatur lewat `SIMPAN`).
- **Pemulihan diuji di CI, bukan hanya didokumentasikan.** Workflow `docker-image` kini
  membuat akun → mencadangkan → **menghapus volume** → memulihkan → memastikan akun itu ada
  lagi, dan memastikan pemulihan kedua ditolak tanpa `--paksa`. Status di `docs/14` naik
  dari ⬜ menjadi ✅.
- **`cek_docker.py` memeriksa skrip cadangan** (S1–S9): penulis berhenti sebelum menyalin,
  `app.db` sendirian bukan cadangan, arsip diverifikasi, layanan hidup lagi, dan `docs/14`
  benar-benar menunjuk kedua skrip. Setiap aturan punya mutasi di `--self-test` (24 mutasi),
  sehingga pemeriksa itu sendiri tidak bisa membusuk diam-diam.

- **Uji lapisan CLI** (`crates/po-app/tests/cli.rs` + uji parsing di `cli.rs`). Sebelumnya
  `main.rs`/`cli.rs` bercakupan **0 %**: semua uji menyentuh fungsi pustaka, bukan perintah yang
  diketik operator. Uji baru menjalankan **biner sungguhan** (`CARGO_BIN_EXE_po-app`) terhadap
  SQLite sementara: `users` pada database kosong, akun tampil tanpa hash, `reset-password`
  berhasil/gagal dengan pesan jelas, dan penolakan saat sandi tidak diberikan.
  Hasilnya terukur: `po-app/src/main.rs` 0 % → 28,12 %, `cli.rs` 0 % → 40 %; total uji CI
  400 → 408 dan cakupan baris 72,43 % → 73,32 % (ambang tetap 71,5 %).

## [0.2.0] — 2026-12-09

### Security

- **Pembaruan darurat `serde` 1.0.229 → 1.0.230.** Versi 1.0.229 (`serde`, `serde_core`,
  `serde_derive`) di-*yank* di crates.io, sehingga job **RUSTSEC** gagal di semua cabang —
  termasuk `main`. Watak `deny.toml` tidak dilunakkan: yang berubah hanya versi di `Cargo.lock`,
  dan checksum arsip barunya dicocokkan dengan arsip crates.io (lihat `serde-1.0.230.crate`).
- Seluruh `uses:` di workflow kini menunjuk **commit SHA**, bukan tag, beserta komentar versinya.
  Tag dapat dipindahkan pemilik repo action; SHA tidak. Dijaga `make pin` (ikut `verify-all`),
  dengan satu pengecualian tertulis: `dtolnay/rust-toolchain` (nama ref = channel toolchain).
- Job **SBOM (CycloneDX)** menghasilkan inventaris dependensi dari `Cargo.lock`
  (302 komponen, purl + checksum SHA-256) dan menyimpannya sebagai artefak 90 hari.

### Fixed

- **Antrean tidak lagi memungut hasil ekstraksinya sendiri.** Setiap ekstraksi dulu selalu
  menambah baris `attachments`; untuk berkas hasil unggahan web, `link_job_attachment` kemudian
  memindahkan job ke lampiran unggahan, sehingga lampiran baru tertinggal **tanpa job** — dan
  `pending_uploads` (definisinya “lampiran tanpa job”) memungutnya lagi pada putaran worker
  berikutnya. Artinya berkas yang sama diekstrak **berulang tanpa henti**, memanggil OCR dan LLM
  setiap putaran. `repo::create_job` kini memakai ulang lampiran dengan SHA-256 yang sama.
  Temuan ini muncul justru saat menghitung antrean untuk halaman daftar PO.
- **Petunjuk di halaman login menyesatkan.** Halaman menyebut `admin@pengadaan.local` sebagai
  "akun contoh dari `db/seed.sql`" dan menyuruh mengganti "kata sandi contoh", padahal seed
  berisi `admin@example.com` dengan hash placeholder yang **tidak dapat dipakai masuk**.
  Petunjuknya kini menyebut akun yang benar dan mengarahkan ke `create-user`; `README.md`
  menjelaskan bahwa akun demo hanya ada setelah `make demo` (database `demo/demo.db`).
- **Cakupan kini punya ambang**: job `cakupan uji` membandingkan angka dengan
  `.github/cakupan-minimum` (71,5 %) dan gagal bila di bawahnya. Sebelumnya job itu hanya
  melaporkan, sehingga cakupan turun 72,99 % → 71,93 % tanpa satu pun job merah.
- Klaim jumlah uji di `README.md` dan `docs/progress.md` dikoreksi 389 → 388 (angka CI).
- **Kontras teks**: `.muted` dan `footer` memakai `#97a2b0`/`#8f9aa8` (2,59:1 dan 2,66:1) dan
  badge peringatan `#a56a00` di atas `#fdf1da` (4,03:1) — ketiganya di bawah ambang WCAG AA
  4,5:1 yang ditemukan axe-core pada keenam halaman. Diganti `#66727f` dan `#8a5900`
  (4,58–5,35:1). `make kontras` menjaga pasangan warna lain tanpa memerlukan peramban.

### Changed

- **Antrean unggahan kini jelas otomatis.** Halaman `/upload` dan halaman konfirmasi tidak lagi
  menyuruh operator menyalin-tempel `po-app extract …` seolah langkah wajib; keduanya menyatakan
  bahwa service `worker` memproses antrean sendiri, dan perintah manual hanya muncul di
  `<details>` sebagai jalur cadangan untuk server yang dijalankan tanpa worker. Daftar PO
  menampilkan berapa berkas yang belum punya hasil ekstraksi
  (`repo::count_pending_uploads`), sehingga “berkas saya tidak muncul” dapat dibedakan dari
  “worker-nya berhenti”. Interval worker 60 → 10 detik: satu query SQLite kosong nyaris tanpa
  biaya, sedangkan menunggu semenit membuat orang mengira sistemnya macet.
- Proteksi `main` kini memakai ruleset **`proteksi-main`** dengan **0 persetujuan** (sebelumnya
  1). Di repo satu orang, GitHub melarang menyetujui PR sendiri, sehingga syarat 1 persetujuan
  membuat setiap PR mustahil digabung. PR wajib, tujuh check wajib, larangan force-push, dan
  larangan hapus branch tetap berlaku. Alasan lengkapnya di `CONTRIBUTING.md` §8.

### Added

- **`po-app users`**: daftar id, email, nama, peran, dan status aktif — **tanpa** hash kata
  sandi. Sebelumnya satu-satunya cara memastikan akun mana yang benar-benar ada adalah membuka
  berkas SQLite dengan alat lain, sehingga "login gagal" tidak bisa dibedakan dari "akun tidak
  ada" tanpa menebak.
- **`po-app reset-password --email ... [--password ...]`** (atau `PO_PASSWORD`): menyetel ulang
  sandi akun yang **sudah ada** dan mencabut seluruh sesinya. Pencabutan sesi bagian dari
  gunanya: bila sandi diganti karena diduga bocor, perangkat yang sudah login tidak boleh tetap
  masuk. Berbeda dari `create-user` yang gagal bila email sudah terdaftar.
- **`docs/20-audit-sistem.md`**: audit menyeluruh — apa yang terbukti tiap job, apa yang hijau
  tetapi tidak membuktikan, dan 14 temuan berprioritas (cakupan tanpa ambang, `COOKIE_SECURE`
  default mati, akun seed, backup manual, jalur provider nyata tak teruji, dll).
- Uji untuk biner `perf` (7 uji): persentil, pengurutan sebelum statistik, konsistensi
  aritmatika dokumen contoh.
- **Lembar kerja pilot** (`docs/19-lembar-kerja-pilot.md`): urutan kerja, anonimisasi, aturan
  *ground truth*, cara mengukur waktu tanpa bias belajar, interpretasi SUS, dan daftar
  keterbatasan yang wajib ditulis di naskah.
- **`make d4-cek`** (`tools/eval/cek_d4.py`): memeriksa `sus.csv`/`waktu.csv` **sebelum** dihitung
  — sel kosong, nilai di luar skala 1–5, responden kembar, PO yang hanya diukur pada satu
  skenario (yang membuat Wilcoxon berpasangan diam-diam membuang data).
- **Kinerja terukur**: biner `perf` di `po-core` mengukur deserialisasi, normalisasi, validasi
  V1–V8, dan skoring dengan p50/p95/p99 (`make perf`), dan menolak berjalan bila p95 melewati
  anggaran. Job CI `kinerja p50/p95 (inti domain)` menyimpan angkanya sebagai artefak.
- **Aksesibilitas terukur**: `make a11y` menjalankan axe-core (WCAG 2.0/2.1 A & AA) pada halaman
  yang benar-benar dirender; hanya dampak `serious`/`critical` yang memblokir. Laporan JSON
  disimpan sebagai artefak, dan batas pemeriksaan otomatis ditulis apa adanya di `docs/06`.

### Changed

- `cargo fmt --check` dan `cargo clippy -- -D warnings` kini **memblokir** di CI (job
  `lint`), setelah keduanya bersih: fmt 48 berkas → 0, clippy **73 peringatan → 0**.
  Diurutkan begitu dengan sengaja: bereskan dulu, tegakkan kemudian.
- Workflow **`format`** (`.github/workflows/format.yml`): menjalankan `cargo fmt --all` di
  runner, membuktikan hasilnya dengan `--check`, lalu membuka PR — untuk kontributor yang
  tidak punya toolchain Rust.

### Ditambahkan

- `docs/04` §7 kini tabel **bukti**, bukan checklist kosong: setiap butir menyebut alat yang
  membuktikannya dan status sebenarnya (`✅ terverifikasi` / `⏳ diukur CI`).
- `manifest.json` merekam **versi library** (`pillow`, `pypdf`, `reportlab`, Python) saat
  dataset dibangun — sebelumnya tidak ada jawaban untuk "dataset ini dibuat dengan versi apa?".
- Job `lint` dan `cakupan` mengirim **angka** lewat anotasi (fmt, jumlah peringatan clippy,
  cakupan per crate), bukan hanya ringkasan yang tidak terbaca dari API.
- `docs/04` §7.1 menjelaskan apa adanya bahwa dataset reproducible **secara isi, bukan byte**
  (89/602 berkas berbeda walau dibangun dua kali dengan lingkungan sama), beserta jalur
  perbaikannya bila kelak dibutuhkan.

### Changed

- Dependensi internal kini menyertakan `version` bersama `path` (mis.
  `po-core = { path = "crates/po-core", version = "0.1.0" }`). Tanpa versi, dependensi itu
  adalah *wildcard* yang ditolak `cargo-deny`, dan ketidakcocokan versi antar crate tidak
  pernah terdeteksi.
- Job CI baru: `cakupan uji (cargo-llvm-cov)` (73,0 % baris saat pertama diukur) dan
  `lisensi & sumber dependensi (cargo-deny)`.
- Dependabot kini **mengabaikan** *major bump* `axum` dan `tower-http` beserta alasannya
  (`docs/16`). PR yang merusak tetap ditutup dengan penjelasan, bukan dibiarkan menua:
  `#10` (rand 0.10), `#11` (tower-http 0.7), `#12` (axum 0.8) — ketiganya gagal CI.

### Ditambahkan
- `CONTRIBUTING.md`, template Issue/PR, dan `dependabot.yml` — aturan kontribusi yang eksplisit.
- `LICENSE` (MIT) yang sebelumnya hanya disebut di metadata tanpa berkasnya.
- `.gitattributes`/`.editorconfig` — normalisasi LF dan diff yang terbaca untuk SQL/Rust.
- `api/openapi.yaml` — kontrak `/api/*` dalam bentuk spesifikasi, divalidasi di CI.
- Job CI **cakupan uji** (`cargo-llvm-cov`) dan **lisensi & sumber dependensi** (`cargo-deny`).

---

## [0.1.0] — 2026-12-07

Tonggak pertama: sistem dapat dipakai ujung-ke-ujung (unggah → OCR → LLM → validasi →
tinjauan manusia), dengan dataset sintetis dan harness evaluasi.

### Ditambahkan
- **Workspace Rust 7 crate**: `po-core`, `po-db`, `po-auth`, `po-ocr`, `po-llm`, `po-app`, `eval`.
- **`po-core`**: uang `i64` rupiah, tanggal Indonesia, NPWP, normalisasi, aturan validasi
  V1–V8, skor keyakinan per field, deteksi prioritas dokumen.
- **Pipeline ekstraksi**: PDF → gambar 300 dpi (Poppler) → OCR Tesseract (`ind+eng`, fitur
  opsional) → LLM JSON ketat → normalisasi → validasi → `needs_review`/`auto_accepted`.
- **Antrean ekstraksi** (`extraction_jobs` + `extract-queue`): ekstraksi tidak berjalan di
  dalam request HTTP.
- **Lapisan web Axum 0.7 (SSR)**: dasbor, login (argon2id + sesi server-side), daftar PO,
  detail, halaman review human-in-the-loop, unggah berkas, pratinjau dokumen dengan bbox.
- **JSON API** `/api/stats|pos|pos/{id}|pos/{id}/review|health` untuk integrasi & klien masa depan,
  dengan kontrak `api/openapi.yaml` (OpenAPI 3.1) yang diperiksa terhadap router setiap commit.
- **CLI `po-app`**: `migrate`, `check`, `status`, `seed`, `seed-synthetic`, `doctor`, `extract`,
  `extract-queue`, `serve`, `create-user`, `hash-password`.
- **Dataset sintetis 200 PO** (88 digital · 52 scan · 44 foto · 16 rusak; 150 normal · 50 mendesak)
  beserta verifikator dan mirror aturan validasi dalam Python.
- **Harness evaluasi E0–E7** (`cargo run -p eval`) + uji ketahanan berkas (E6b).
- **Dokumentasi `docs/00`–`docs/18`**, termasuk keputusan web (`docs/16`), spike WASM (`docs/17`),
  dan kontrak API (`docs/18`).
- **CI 10 job**: build+test, e2e HTTP, fmt+clippy, `cargo audit`, `cargo deny` (lisensi & sumber),
  cakupan `cargo-llvm-cov`, verify-all (termasuk kontrak API), uji asap image, tangkapan layar
  BAB 4, kunci dependensi.
- **Deployment**: `Dockerfile` multi-stage (Tesseract + Poppler di image), `docker-compose.yml`
  (app + worker, volume data), `deploy/Caddyfile`.

### Diubah
- Antarmuka web diputuskan **SSR + JSON API** (tanpa JavaScript); Leptos/WASM ditunda dengan
  pemicu dan lembar ukur tercatat (`docs/16`, `docs/17`).
- `make serve` membaca konfigurasi dari *environment*; berkas `.env` dimuat otomatis hanya
  oleh `docker compose` (didokumentasikan di `docs/00` §3).

### Diperbaiki
- **Duplikasi data**: unggahan ulang berkas yang sama tidak lagi menggandakan baris lampiran
  (dikunci SHA-256).
- **Jejak audit atomik**: koreksi dan entri audit ditulis dalam satu transaksi; kegagalan audit
  membatalkan perubahan (sebelumnya hanya dilaporkan lewat `audit_written: false`).
- **N+1 pada daftar PO**: satu peta nama supplier menggantikan satu query per baris.
- **Database berskema tanpa `_sqlx_migrations`** kini ditolak dengan pesan yang menyebut
  `make db-reset`, bukan galat SQL mentah.
- **CSRF**: pemeriksaan `Origin`/`Referer`/`Sec-Fetch-Site` untuk semua `POST`, dengan
  perbandingan yang tidak sensitif skema dan menerima `Host` ∪ `X-Forwarded-Host`.
- **Pembatas login**: kunci gabungan (IP + akun) dan batas agregat per IP; `X-Forwarded-For`
  hanya dipercaya saat `TRUST_PROXY=1`.
- **Retry & timeout LLM** disamakan untuk semua provider; kesalahan jaringan tidak lagi
  menggantung tanpa batas.
- **WAL SQLite** + `synchronous=NORMAL` untuk penulisan yang lebih tahan gangguan.
- Jumlah tabel pada dokumentasi dikoreksi (8 → **10**: termasuk `app_settings`, `sessions`).

### Keamanan
- `cargo audit` **blocking** di CI: 0 kerentanan; satu advisory *unmaintained* (`RUSTSEC-2026-0543`,
  `chrono`) dikecualikan secara eksplisit dengan alasan dan rencana keluar di `audit.toml`.
- `SECURITY.md`: model ancaman, batas pemakaian, dan larangan yang jelas (tanpa HTTPS/proxy,
  akun seed di produksi, `COOKIE_SECURE` tidak disetel pada HTTPS, `TRUST_PROXY` dengan port terbuka).
- CSP ketat (`script-src 'self'`), `X-Frame-Options: DENY`, cookie `HttpOnly` + `SameSite=Lax`.

---

## Catatan riwayat

Proyek ini dikembangkan sebagai bagian dari skripsi. Riwayat terperinci per sesi kerja ada di
[`docs/progress.md`](docs/progress.md); angka evaluasi hanya sah bila berasal dari
`cargo run -p eval` (lihat [`docs/06`](docs/06-pengujian-dan-evaluasi.md)).
