# 20 — Audit Status Sistem (2026-12-08)

Dokumen ini menjawab satu pertanyaan: **"hijau" itu membuktikan apa, dan tidak membuktikan apa?**

Tujuannya bukan menakut-nakuti. Seluruh job CI memang hijau, dan itu bukan kebetulan — tetapi
hijau berarti "tidak ada yang gagal di antara yang diperiksa". Dokumen ini memisahkan tiga hal
yang sering tercampur: yang **terbukti**, yang **terlihat hijau tetapi tidak membuktikan**, dan
yang **tidak diperiksa sama sekali**.

---

## 1. Angka saat ini

Diukur dari CI pada `main` (`de314f2`), bukan dari ingatan:

| Metrik | Nilai | Sumber |
|---|---|---|
| Uji | **388 lulus**, 0 `#[ignore]`, 0 `todo!`/`unimplemented!` | anotasi job `build + test` |
| Cakupan baris | **71,93 %** (17 292 baris, 4 853 tidak tercakup) | job `cakupan uji` |
| Cakupan fungsi | 73,61 % | idem |
| fmt + clippy | bersih, `-D warnings` | job `fmt + clippy (wajib)` |
| `cargo audit` | 1 pengecualian berdokumen (`chrono`, *unmaintained*) | `audit.toml` |
| axe-core | 0 pelanggaran `serious`/`critical` di 6 halaman | job `aksesibilitas` |
| Kinerja inti domain | p50 **0,14 ms** · p95 **0,15 ms** per dokumen 40 item | job `kinerja` |
| SBOM | 302 komponen (295 pihak ketiga) | job `SBOM` |

---

## 2. Setiap job membuktikan apa, dan tidak membuktikan apa

| Job | Wajib? | Membuktikan | **Tidak** membuktikan |
|---|---|---|---|
| `build + test` | ✅ | 388 tes lulus di toolchain asli | perilaku di bawah beban |
| `fmt + clippy (wajib)` | ✅ | gaya & lint bersih | kebenaran logika |
| `e2e web` | ✅ | alur unggah→ekstraksi→review jalan dengan server sungguhan | peramban sungguhan (memakai `curl`) |
| `RUSTSEC` | ✅ | tidak ada kerentanan dikenal di dependensi | kerentanan di lapisan OS image |
| `cargo-deny` | ✅ | lisensi & sumber sesuai kebijakan | kualitas dependensi |
| `cakupan uji` | ✅ | cakupan **terukur** (kini juga **dengan ambang**) | apakah yang diuji memang berarti |
| `make verify-all` | ✅ | perkakas Python & dataset konsisten | logika Rust |
| `aksesibilitas (axe-core)` | ❌ | tidak ada pelanggaran WCAG yang terdeteksi mesin | alur yang masuk akal bagi pembaca layar |
| `kinerja p50/p95` | ❌ | inti domain jauh di bawah anggaran | latensi end-to-end (LLM, OCR, DB) |
| `SBOM` | ❌ | isi dependensi tercatat & berhash | ada tidaknya kerentanan |
| `build image + uji asap` | ❌ | image menyala & menjawab | perilaku aplikasi penuh |
| `eval E0`, `kunci dependensi` | manual | baseline & penguncian lockfile | — |
| CodeQL | ❌ | pola berbahaya yang dikenali alat | logika bisnis |

Empat job berguna tetapi **tidak wajib**: aksesibilitas, kinerja, SBOM, CodeQL. Artinya,
regresi di sana bisa masuk ke `main` tanpa ada yang menghalangi — lihat temuan P1-5.

> **Diperbarui 2026-12-10:** temuan ini **ditutup**. Aksesibilitas dan kinerja dirangkum job
> `gerbang kualitas (wajib)` yang menolak hasil selain `success` — termasuk job `skipped`,
> yang oleh GitHub dianggap lulus — dan sejak 10 Desember job itu juga **check wajib ke-8** di
> ruleset `proteksi-main`. Bentuk gerbang dipilih agar aturan proteksi tidak perlu disentuh lagi
> bila kelak ada job sinyal ketiga; logika putusannya diuji (anggaran kinerja dibuktikan
> menggigit lewat exit 1, ambang aksesibilitas lewat `aksesibilitas.py --self-test`).

---

## 3. Temuan

### P0 — sebaiknya selesai sebelum dipakai orang lain

**1. Cakupan tidak punya ambang.** Sampai PR ini, job cakupan hanya **melaporkan**. Buktinya
bukan teori: menambahkan satu biner 300 baris (`po-core/src/bin/perf.rs`) menurunkan cakupan
**72,99 % → 71,93 %**, dan **seluruh 13 job tetap hijau**.
→ Diperbaiki di PR ini: `.github/cakupan-minimum` (71,5 %) dibaca job, dan build gagal bila di
bawahnya. Uji untuk biner itu juga ditambahkan supaya tidak sekadar menurunkan angka.

**2. `COOKIE_SECURE` default mati.** Cookie sesi dikirim tanpa `Secure` kecuali `COOKIE_SECURE=1`
(`web/auth_mw.rs:118`). Di `localhost` itu benar; di VPS lewat HTTP polos, token sesi bisa
disadap di jaringan yang sama. Wajib `1` begitu HTTPS aktif.

**3. Akun seed ber-kata-sandi contoh.** `db/seed.sql` + `create-user` dipakai untuk demo. Bila
`seed` dijalankan di server yang bisa diakses orang lain dan akun itu tidak dihapus, ada akun
dengan kata sandi yang diketahui publik.

**4. Backup hanya manual.** `docs/14` menyebut `tar` direktori data; tidak ada jadwal, tidak ada
uji *restore*. SQLite tanpa backup = kehilangan seluruh data pilot sekaligus.

### P1 — sebelum sidang

**5. Empat job berguna tidak wajib** (tabel §2). Rekomendasi: jadikan **aksesibilitas** dan
**kinerja** wajib (masing-masing < 5 menit, deterministik). SBOM & CodeQL tetap pemberi sinyal.

> **Diperbarui 2026-12-10:** selesai — `gerbang kualitas (wajib)` menolak `skipped` dan sudah
> menjadi check wajib ke-8 di ruleset. Lihat catatan §2.

**6. Jalur provider nyata tidak pernah dieksekusi di CI.** Semua uji memakai `LLM_PROVIDER=mock`
dan `OCR_ENGINE=mock` — keputusan yang benar (tanpa API key, tanpa biaya), tetapi berarti
pembacaan respons OpenAI/Gemini hanya diuji terhadap fixture. Perubahan format API provider baru
akan terdeteksi saat dipakai, bukan saat commit.

> **Diperbarui 2026-12-09:** ditutup — `crates/po-llm/tests/fixtures/` berisi bentuk respons
> dari dokumentasi resmi (termasuk medan yang tidak kita pakai), dan uji HTTP lokal
> membuktikan kebijakan retry: kuota habis tidak diulang, 429 sementara diulang, 4xx
> diteruskan apa adanya.

**7. Tidak ada uji beban/konkurensi.** WAL + `busy_timeout 10 s` (`po-db/src/lib.rs:42`) dirancang
untuk dua proses (web + `extract-queue`) menulis bersamaan, tetapi tidak ada uji yang menjalankan
dua penulis sungguhan.

> **Diperbarui 2026-12-09:** temuan ini sudah ditutup — `crates/po-db/tests/konkurensi.rs`
> menjalankan dua penulis bersamaan dalam empat skenario (lihat §7). Teks aslinya dibiarkan utuh
> karena dokumen ini bukti bertanggal.

**8. `eval/src/main.rs` cakupan 41,48 %** — terendah di repo. Ironisnya, biner inilah yang
menghasilkan angka BAB 5, jadi kesalahan di sana paling mahal.

### P2 — diketahui dan sengaja diterima

**9.** Tidak ada fuzz/proptest (keputusan lingkup Tier 3).
**10.** Tidak ada pemindaian image (trivy); `cargo audit` + `deny` + SBOM menutup **dependensi**,
bukan paket OS di image.
**11.** Tidak ada reset kata sandi, tidak ada MFA; peran hanya `admin` dan `pimpinan`.
**12.** 147 `unwrap/expect` di kode non-uji; 16 di lapisan web, sebagian besar di dalam modul uji
inline. Panic di handler memutus koneksi, bukan 500 yang rapi — patut diketahui, bukan diburu.
**13.** `build image + uji asap` path-filtered: PR yang tidak menyentuh Docker/Cargo tidak
membangun image.

### Drift dokumentasi

**14.** `README.md` dan `docs/progress.md` menyebut **389** uji; CI menghitung **388**.
Selisih satu. Diperbaiki di PR ini, dan angka di dokumen ini diambil dari CI, bukan disalin.

---

## 4. Yang sudah kuat — jangan diutak-atik

Ini bukan pujian, ini daftar agar tidak "diperbaiki" tanpa alasan:

- **CSRF**: `Sec-Fetch-Site` + `Origin`/`Referer`, dengan alasan tertulis di kode
  (`web/mod.rs:224`) — termasuk mengapa `curl` tanpa header tetap diterima.
- **Cookie**: `HttpOnly`, `SameSite=Lax`, `Secure` opt-in yang didokumentasikan.
- **Kata sandi**: argon2id; token sesi disimpan sebagai SHA-256, bukan token mentah.
- **Unggahan**: batas ukuran berlapis (`DefaultBodyLimit` + `MAX_FILE_BYTES`) dan *magic bytes*
  `%PDF` — bukan sekadar ekstensi.
- **Error**: `WebError::Internal` → pesan generik "Terjadi kesalahan" (tidak membocorkan detail).
- **SQLite**: WAL + `synchronous=NORMAL` + `busy_timeout`.
- **Higiene kode**: 0 `todo!`, 0 `unimplemented!`, 0 `#[ignore]` — tidak ada uji yang "dimatikan".
- **Proteksi branch**: ruleset `proteksi-main`, PR wajib, 7 check wajib, tanpa force-push.

---

## 5. Urutan perbaikan yang saya sarankan

| # | Tindakan | Perkiraan | Kenapa di urutan ini |
|---|---|---|---|
| 1 | ~~Ambang cakupan~~ (PR ini) | — | sudah |
| 2 | Backup terjadwal + uji *restore* | 30 menit | data pilot tidak bisa diulang |
| 3 | `COOKIE_SECURE=1`, `TRUST_PROXY=1`, hapus akun seed di server | 10 menit | risiko langsung saat dipakai |
| 4 | Jadikan aksesibilitas + kinerja wajib | 5 menit | nilainya hilang bila tidak memblokir |
| 4a | ↳ ~~diklik di ruleset~~ — **selesai 2026-12-10**: check wajib ke-8 | — | butuh admin; token otomasi ditolak `403` |
| 5 | Uji konkurensi dua penulis | 1–2 jam | satu-satunya klaim arsitektur yang belum diuji |
| 6 | Fixture respons provider nyata | 2 jam | perubahan API provider |

---

## 6. Cara mengulang audit ini

```bash
# angka yang dikutip di §1 — dari CI, bukan dari ingatan
gh api repos/<owner>/<repo>/commits/main/check-runs --jq '.check_runs[] | "\(.name): \(.conclusion)"'

# anotasi job tertentu (cakupan, kinerja, aksesibilitas)
gh api repos/<owner>/<repo>/commits/main/check-runs \
  --jq '.check_runs[] | select(.name|test("cakupan")) | .id' \
  | xargs -I{} gh api repos/<owner>/<repo>/check-runs/{}/annotations --jq '.[].message'

# higiene kode
grep -rn "#\[ignore\]" crates eval --include=*.rs     # harus kosong
grep -rn "todo!\|unimplemented!" crates eval --include=*.rs   # harus kosong

# proteksi branch benar-benar berlaku
gh api repos/<owner>/<repo>/rules/branches/main --jq '.[].type'
```

---

## 7. Pembaruan 2026-12-09 — setelah PR #31

§1 sengaja **tidak** ditulis ulang: dokumen ini bukti bertanggal, dan angka yang berubah setiap
minggu membuatnya tidak dapat dipercaya sebagai bukti. Yang berubah dicatat di sini.

| Butir | Saat audit (§1) | Sekarang | Sumber |
|---|---|---|---|
| Uji | 388 | **408** | anotasi `build + test` |
| Cakupan baris | 71,93 % | **73,32 %** | job `cakupan uji` |
| Cakupan fungsi | 73,61 % | **75,29 %** | idem |
| `po-app/src/main.rs` | **0,00 %** | **28,12 %** | idem |
| `po-app/src/cli.rs` | **0,00 %** | **40,00 %** | idem |
| CSP | `script-src 'self' 'unsafe-inline'` (klaim README: `'self'`) | **`script-src 'none'`** | `web/mod.rs` |
| HSTS | tidak ada, juga tidak di Caddy | **`deploy/Caddyfile`, `max-age=31536000`** | `deploy/Caddyfile` |
| `COOKIE_SECURE` kosong | senyap | **peringatan saat `serve`** bila bind non-loopback | `config::peringatan_cookie_secure` |
| Resep cadangan README | `compose cp app.db` (bocor WAL) | `stop` + `tar` seluruh volume | `README.md`, `docs/14` |
| Uji konkurensi dua penulis | tidak ada | **4 uji** di `crates/po-db/tests/konkurensi.rs` | job `build + test` |

`#![forbid(unsafe_code)]` sekarang dipasang di **9 akar crate** (lib, main, dan
`bin/perf`), bukan hanya di `lib.rs` — atribut di pustaka tidak melindungi biner. Penjaganya
`tools/ci/cek_atribut.py` (dengan self-test) yang membaca daftar `members` dari `Cargo.toml`,
jadi crate baru ikut diperiksa sejak commit pertama dan tidak bisa "lupa" diam-diam.

Yang **tetap** ada di §5 dan belum dikerjakan: hanya data yang memang milik pemilik repo —
30 PO *ground truth* dan eksperimen E1–E4 dengan kunci API sungguhan; `make eval-siap`
menunjukkan sisanya baris per baris. Aksesibilitas dan kinerja kini **check wajib** (gerbang
`gerbang kualitas (wajib)`, diaktifkan 2026-12-10). Backup + uji *restore* (PR #34), uji
konkurensi dua penulis (PR #39), kebijakan coba-ulang job (PR #35), dan fixture respons provider
nyata (PR #40) sudah ditutup sejak audit ini ditulis.
Celah `main.rs`/`cli.rs` yang tadinya 0 % sudah ditutup — itulah satu-satunya temuan P0 §3 yang
hilang dari daftar ini.
