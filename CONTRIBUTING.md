# Panduan Kontribusi

Terima kasih sudah meluangkan waktu. Dokumen ini menjelaskan **cara kerja yang diharapkan**
supaya perubahan Anda bisa masuk tanpa bolak-balik review.

Prasyarat & cara menjalankan proyek: [`docs/00-mulai-cepat.md`](docs/00-mulai-cepat.md)
(Linux, macOS, Windows/WSL 2, atau Docker).

---

## 1. Tiga aturan yang tidak boleh dilanggar

Repo ini punya invariants yang diuji otomatis. PR yang melanggarnya akan ditolak, bukan
"didiskusikan":

| Aturan | Artinya | Bukti yang dijaga |
|---|---|---|
| **Human-in-the-loop** | Status `approved` hanya boleh ditulis oleh aksi manusia lewat halaman review/`POST /po/:id/approve`. Tidak boleh ada jalur otomatis (skor tinggi, seed, migrasi, skrip). | uji e2e alur review; review kode |
| **Uang = `i64` rupiah** | Tidak ada `f64` di jalur nominal. Parsing "1.500.000,00" → `1500000`. | `po-core` uji unit + `tools/dataset/verify.py` |
| **Angka BAB 5 hanya dari `cargo run -p eval`** | Jangan mengutip angka dari skrip Python, perkiraan, atau mock sebagai akurasi nyata. | `docs/06`, `eval/report.md` |

## 2. Menyiapkan lingkungan

```bash
make setup            # .env + dependensi Python + folder unggahan
make dataset          # 200 dokumen sintetis
cargo build --workspace
make db-reset && make migrate
```

Untuk pemakaian OCR/LLM sungguhan, lihat `docs/00` § "Memakai OCR & LLM sungguhan".
**Jangan pernah** commit `.env`, API key, `db/app.db`, `data/synthetic/`, atau `demo/`.

## 3. Alur kerja

```text
main ──► cabang Anda ──► PR ──► CI hijau ──► review ──► merge
```

1. **Cabang** dari `main` terbaru. Nama: `fix/<ringkas>`, `feat/<ringkas>`, `docs/<ringkas>`.
2. **Commit kecil dan bermakna.** Format pesan memakai *Conventional Commits*:
   `fix:`, `feat:`, `docs:`, `test:`, `refactor:`, `ci:`, `deps:`, `build:`.
   Contoh: `fix(db): tolak database berskema tanpa catatan migrasi`.
3. **Satu PR = satu tujuan.** PR yang mencampur "perbaikan bug + reformat seluruh repo"
   akan diminta dipecah.

## 4. Sebelum membuka PR

Jalankan sendiri, jangan menunggu CI:

```bash
cargo fmt --all                     # format
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace              # 408 uji saat ini
make verify-all                     # verifikasi tanpa Rust
bash tools/e2e/smoke.sh             # alur HTTP nyata (butuh server, lihat skripnya)
```

Semua job CI yang wajib hijau:

| Job | Yang diperiksa |
|---|---|
| `build + test` | kompilasi + seluruh uji per crate |
| `e2e web` | server sungguhan: login → unggah → ekstraksi → review → setujui |
| `fmt + clippy` | gaya & lint |
| `RUSTSEC (cargo audit)` | kerentanan dependensi (blocking; pengecualian hanya lewat `audit.toml`) |
| `lisensi & sumber (cargo-deny)` | lisensi dependensi, crate duplikat, sumber tak sah |
| `cakupan uji (cargo-llvm-cov)` | angka cakupan, diunggah sebagai artefak |
| `kontrak API divalidasi` | `api/openapi.yaml` sah dan sesuai rute |
| `make verify-all` | dataset, skema DB, pratinjau web, bahan BAB 5, aturan deploy, pagar kode dokumen |
| `build image + uji asap` | Dockerfile + image berjalan & sehat |

## 5. Mengubah hal tertentu: berkas yang wajib ikut

| Anda mengubah… | Wajib ikut diperbarui |
|---|---|
| **Skema database** | `migrations/000N_*.sql` **baru** (jangan ubah yang lama) + `db/schema.sql` (dijaga sama oleh `tools/db/check_schema_parity.py`) + model di `po-db` |
| **Aturan validasi V1–V8** | `po-core` + uji + `tools/dataset/check_validation_rules.py` (mirror Python) + `docs/03` |
| **Rute baru** | `web/mod.rs` (rute) + uji kontrak di `tests/e2e_web.rs` + `api/openapi.yaml` bila itu `/api/*` + `docs/09` |
| **Perubahan keamanan** (CSP, cookie, CSRF, pembatas) | `SECURITY.md` + `docs/15` + uji |
| **Dependensi** | `Cargo.lock` ikut berubah (commit bersama), `docs/15` § versi, `audit.toml` bila ada advisory |
| **Keputusan arsitektur** | `docs/16` (atau ADR baru) — jangan biarkan 4 dokumen menyebut arsitektur berbeda |
| **Perilaku yang dilihat pengguna** | `README.md` + `CHANGELOG.md` |

## 6. Menulis uji yang diharapkan

- **Uji perilaku, bukan implementasi.** Contoh baik: "database berskema tanpa `_sqlx_migrations` ditolak dengan pesan yang menyebut `make db-reset`".
- **Sertakan kasus batas yang pernah gagal.** Setiap perbaikan bug disertai uji yang gagal sebelum perbaikan dan lulus sesudahnya.
- **Jangan bergantung pada jaringan, waktu, atau urutan uji.** Uji e2e memakai folder sementara per uji; lihat `tests/e2e_web.rs`.
- **Jangan menulis angka yang belum diukur** di komentar/uji (mis. "lebih cepat 3×" tanpa pembanding).

## 7. Gaya kode

- **Komentar menjelaskan "mengapa", bukan "apa".** Kalimat seperti "dulu ini gagal karena …" sangat dihargai — itu alasan kode terlihat seperti sekarang.
- **Bahasa komentar & dokumen: Indonesia**; identifier kode: Inggris (`fn list_recent`).
- **HTML selalu lewat `esc()`** untuk nilai dinamis (`crates/po-app/src/web/templates.rs`).
- **SQL selalu parameter terikat** (`?1`, `?2`). SQL dinamis harus dibungkus `sqlx::AssertSqlSafe` dengan komentar alasan.
- Jalankan `cargo fmt` sebelum commit; jangan menambahkan format manual yang dilawan `rustfmt`.
- **Tidak ada Rust di mesin Anda?** Jangan menyerah pada format. Jalankan workflow
  **`format`** (Actions → *format* → *Run workflow*) dengan `terapkan: true`. Ia menjalankan
  `cargo fmt --all` di runner, membuktikan hasilnya bersih dengan `cargo fmt --all -- --check`,
  lalu membuka PR `chore/rustfmt-otomatis` — bukan mendorong langsung ke `main`.
- Job `lint` **memblokir** untuk `fmt` maupun `clippy -D warnings` (keduanya nol per
  2026-12-08). Peringatan baru berarti PR merah; perbaiki, atau beri `#[allow(...)]`
  **dengan komentar alasannya** di baris yang sama. Mematikan job bukan pilihan.

## 8. Review PR

Reviewer memeriksa, berurutan: (1) invariant di §1, (2) uji yang membuktikan klaim,
(3) pengaruh ke data pengguna/migrasi, (4) dokumen yang ikut berubah, (5) gaya.

Bila Anda menerima permintaan perubahan, **jawab dengan commit baru** (jangan force-push
riwayat yang sudah direview) kecuali diminta sebaliknya.

### Proteksi `main` (pengaturan repo, bukan berkas)

`main` dilindungi oleh **ruleset** bernama `proteksi-main` di *Settings → Rules → Rulesets*:
wajib PR, **0 persetujuan**, riwayat linear (tanpa force-push, tanpa penghapusan branch), dan
**delapan status check wajib**:

| # | Nama check |
|---|---|
| 1 | `build + test` |
| 2 | `e2e web (server sungguhan + curl)` |
| 3 | `fmt + clippy (wajib)` |
| 4 | `RUSTSEC (cargo audit)` |
| 5 | `lisensi & sumber dependensi (cargo-deny)` |
| 6 | `cakupan uji (cargo-llvm-cov)` |
| 7 | `make verify-all (tanpa Rust)` |
| 8 | `gerbang kualitas (wajib)` |

`gerbang kualitas (wajib)` tidak menguji apa pun sendiri; ia memeriksa `needs.*.result` dari
`aksesibilitas (axe-core)` dan `kinerja p50/p95 (inti domain)` dan gagal bila salah satunya
bukan `success`. Dua alasan bentuk ini dipilih alih-alih menandai kedua job langsung:

1. GitHub menganggap check **skipped** sebagai lulus. Job yang berhenti karena `if:` bisa lolos
   diam-diam; gerbang ini menolaknya.
2. Satu check wajib cukup ditambah `needs`-nya bila nanti ada job sinyal ketiga.

Check ke-8 itu diaktifkan 2026-12-10 lewat *Settings → Rules → Rulesets → `proteksi-main` →
Required status checks*. Catatan untuk lain kali: token otomasi (`GITHUB_TOKEN`/aplikasi)
**tidak** berwenang mengubah ruleset — percobaan lewat API berakhir
`403 Resource not accessible by integration`, jadi langkah ini selalu butuh admin repo.

**Tiga job sengaja TIDAK dijadikan wajib**, dan alasannya bukan kelalaian:

- `build image + uji asap` hanya berjalan bila berkas yang memengaruhinya berubah
  (`Dockerfile`, `crates/**`, `Cargo.*`, …). Menjadikannya wajib akan membuat PR dokumentasi
  menunggu pemeriksaan yang tidak akan pernah muncul.
- `eval E0 baseline` dan `kunci dependensi` hanya berjalan lewat *Run workflow* manual.
- `SBOM`, `tangkapan layar`, dan kedua job masukan gerbang (`aksesibilitas`, `kinerja`) tidak
  perlu wajib sendiri: gerbang sudah mewakili keduanya, dan status wajib ganda hanya membuat
  daftar di ruleset lebih mudah basi.

> Bila nama job di `ci.yml` berubah, daftar di ruleset **harus diperbarui**. Kalau tidak, PR
> akan menunggu check yang tidak pernah muncul — kegagalan yang membingungkan karena tidak
> ada yang merah, hanya tidak ada yang selesai.

#### Kenapa 0 persetujuan, bukan 1

Bukan karena peninjauan tidak penting, tetapi karena **GitHub tidak mengizinkan siapa pun
menyetujui pull request miliknya sendiri** (`Can not approve your own pull request`). Di repo
satu orang, syarat "1 persetujuan" membuat setiap PR **tidak mungkin** digabung — aturan yang
tidak bisa dipatuhi, dan yang pasti berakhir dengan `--admin` atau mematikan aturan.

Yang tetap berlaku dengan 0: PR tetap wajib (tidak ada push langsung), tujuh check tetap wajib,
riwayat tetap tidak bisa di-force-push atau dihapus. **Naikkan ke 1 (atau 2) begitu ada peninjau
kedua** — saat itu angkanya baru bermakna.

Dua jebakan yang sudah memakan waktu, ditulis supaya tidak terulang:

1. **Classic branch protection tidak punya pilihan 0.** Di *Settings → Branches*, "Required
   number of approvals" hanya 1–6. Untuk 0, harus memakai **ruleset**, dan rule klasik untuk
   `main` harus dihapus — dua mekanisme ini terpisah, menghapus yang satu tidak menghapus yang
   lain.
2. **Ruleset tanpa target branch tidak melindungi apa pun.** `branches/main.protected` bisa
   bernilai `true` sementara tidak ada satu aturan pun yang berlaku.

Cara memastikan aturannya benar-benar hidup (bukan sekadar tersimpan):

```bash
# harus berisi 4 aturan: deletion, non_fast_forward, pull_request, required_status_checks
gh api repos/<owner>/<repo>/rules/branches/main --jq '.[].type'

# harus memuat "~DEFAULT_BRANCH" atau "main", bukan daftar kosong
gh api repos/<owner>/<repo>/rulesets --jq '.[0] | .conditions.ref_name.include'
```

## 9. Melaporkan bug & keamanan

- Bug biasa: buka issue memakai template yang tersedia; sertakan langkah reproduksi,
  keluaran `po-app doctor`, dan versi (`cargo --version`, `git log -1 --oneline`).
- **Kerentanan keamanan: jangan lewat issue publik.** Ikuti [`SECURITY.md`](SECURITY.md).

## Daftar berkas pendukung (bukan kode aplikasi)

| Berkas | Fungsi | Diuji oleh |
|---|---|---|
| `LICENSE` | lisensi MIT yang disebut `Cargo.toml` | — |
| `deny.toml` | kebijakan lisensi & sumber dependensi | job `lisensi & sumber dependensi` |
| `api/openapi.yaml` | kontrak `/api/*` | `make api-validate` (juga bagian `make verify-all`) |
| semua `uses:` di `.github/workflows/` | dipin ke commit SHA + komentar versi | `make pin` (juga bagian `make verify-all`) |
| `tools/ci/sbom.py` | SBOM CycloneDX 1.5 dari `Cargo.lock` | job `SBOM (CycloneDX)` di CI |
| `tools/ci/cek_kontras.py` | kontras warna teks ≥ 4,5:1 (WCAG AA) | `make kontras` (juga bagian `make verify-all`) |
| `tools/ci/cek_pagar.py` | pagar kode Markdown: tidak bersarang, tidak menggantung, bahasanya dikenal | `make dokumen` (juga bagian `make verify-all`), dengan 4 mutasi di `--self-test` |
| `tools/ci/cek_angka.py` | angka di dokumentasi: jumlah uji, jumlah job CI, jumlah crate, ambang cakupan | `make angka` (juga bagian `make verify-all`); di CI diperiksa terhadap log `cargo test` yang sesungguhnya |
| `tools/demo/aksesibilitas.py` | pelanggaran WCAG yang bisa dideteksi mesin | job `aksesibilitas (axe-core)` |
| `audit.toml` | pengecualian RUSTSEC beserta alasannya | job `RUSTSEC` |
| `.gitattributes` / `.editorconfig` | normalisasi LF & format minimal | — |
| `.github/dependabot.yml` | pembaruan dependensi mingguan, dikelompokkan | PR Dependabot melewati CI yang sama |
| `CONTRIBUTING.md`, template Issue/PR | aturan kontribusi | review manusia |
| `CHANGELOG.md` | riwayat versi | — |

## 10. Lisensi kontribusi

Dengan mengirim PR, Anda setuju kontribusi tersebut dilisensikan di bawah MIT
(lihat [`LICENSE`](LICENSE)).
