# 17 — Spike antarmuka Leptos (WASM): apa yang dikerjakan, apa yang belum

Dokumen ini melanjutkan keputusan di [`docs/16`](16-keputusan-web-axum-ssr.md): lapisan web
tetap **Axum SSR + JSON API**, dan Leptos ditunda **sampai ada bukti**. Spike di
`spike/leptos/` adalah bukti yang diminta — sekaligus cara mengukur biayanya.

---

## 1. Status singkat

| Hal | Keadaan |
|---|---|
| Kode spike | ✅ ada: `spike/leptos/` (CSR + `gloo-net`, ±330 baris termasuk uji) — **ditulis untuk API Leptos 0.6**, sedangkan `Cargo.toml` kini meminta 0.8 (lihat §3) |
| Skrip penjalan | ✅ `tools/spike/leptos.sh` (`--cek`, `--pasang`) |
| Compile & jalankan | ⚠️ **belum** dijalankan di sandbox ini: tidak ada `cargo`, `rustup`, maupun `trunk`, dan sandbox tidak bisa mengakses crates.io |
| Pengaruh ke aplikasi | **nol**: crate ini punya workspace sendiri dan dikecualikan di `Cargo.toml` akar, jadi `cargo build --workspace` (dan seluruh CI) tidak menyentuhnya |
| Pengaruh ke keputusan | belum mengubah apa pun — promosi hanya setelah angka §5 terisi |

Kalimat untuk sidang, apa adanya: *"Antarmuka utama memakai SSR Axum. Sebagai uji kelayakan,
kami membangun pratinjau baca-saja berbasis WebAssembly di atas JSON API yang sama; hasil
pengukurannya menjadi dasar keputusan apakah lapisan reaktif dipromosikan."*

## 2. Isi spike

| Berkas | Isi |
|---|---|
| `spike/leptos/Cargo.toml` | `leptos 0.8 (csr)` (dinaikkan Dependabot, PR #6), `gloo-net`, `serde`, `console_error_panic_hook`; `[workspace]` kosong → workspace sendiri |
| `spike/leptos/src/main.rs` | `App`, `Tabel`, `ambil_daftar` (fetch `/api/pos`), formatter `rupiah()` dari `i64`, 2 uji unit |
| `spike/leptos/index.html` | kerangka Trunk (`data-trunk rel="rust"`), `<noscript>` yang mengarahkan ke halaman SSR |
| `spike/leptos/Trunk.toml` | dev server :8080 + `[[proxy]]` ke :3000 |
| `spike/leptos/style.css` | gaya minimal agar tabel terbaca |
| `tools/spike/leptos.sh` | memeriksa `cargo`/target `wasm32`/`trunk`/server :3000, lalu `trunk serve` |

### Keputusan teknis di dalam spike

1. **CSR, bukan SSR+hidrasi.** Tujuan spike adalah mengukur klien WASM di atas API yang
   sudah ada. SSR+hidrasi Leptos berarti mengganti `templates.rs` (256 baris) dan
   `review.rs` (1.020 baris) — itu pekerjaan yang justru ingin dihindari sampai terbukti perlu.
2. **Baca-saja.** Tanpa tombol setujui/koreksi, tidak ada jalan pintas yang bisa melewati
   `human-in-the-loop`. Menulis tetap hanya di halaman SSR yang sudah diuji e2e.
3. **Versi Leptos: 0.8 dipatok, kode masih 0.6 — dan ini tercatat, bukan disembunyikan.**
   Awalnya `Cargo.toml` mematok 0.6. Dependabot menaikkannya ke 0.8 (PR #6) sementara
   `src/main.rs` ditulis untuk API 0.6 (signal, `IntoView`, ekstraktor berbeda). Karena spike
   berada di luar workspace dan tidak pernah dikompilasi CI, badge hijau pada PR itu tidak
   membuktikan apa pun.

   Konsekuensi praktis: **spike belum tentu bisa dikompilasi**. Bila kelak dikerjakan, pilih
   salah satu — turunkan pin ke 0.6 (paling kecil risikonya), atau migrasikan kode ke 0.8
   beserta ujinya dalam satu commit. Jangan menaikkan versi tanpa menyesuaikan kode: itu
   membuat berkas ini menjadi klaim palsu.
4. **Uang tetap `i64`.** `rupiah()` menyisipkan titik ribuan pada bilangan bulat — tidak ada
   `f64` di jalur nominal, konsisten dengan aturan repo.
5. **Proxy satu-asal, bukan CORS.** Permintaan dari :8080 diteruskan Trunk ke :3000 sehingga
   cookie sesi (per *host*, bukan per port) tetap terpakai dan CSP aplikasi tidak perlu diubah.

## 3. Menjalankan

```bash
# Terminal 1
cargo run -p po-app -- serve            # http://localhost:3000

# Terminal 2
bash tools/spike/leptos.sh --pasang     # sekali: target wasm32 + trunk bila belum ada
bash tools/spike/leptos.sh              # trunk serve → http://127.0.0.1:8080
```

Masuk dulu di `http://localhost:3000/login`, lalu buka `http://127.0.0.1:8080`.
Tabel PO harus muncul; filter status dan tombol halaman bekerja **tanpa** memuat ulang.

Kalau ada galat kompilasi, itu **informasi**, bukan kegagalan proses: catat pesan dan versi
(`rustc --version`, `trunk --version`) di `docs/progress.md`, lalu perbaiki kode spike-nya —
jangan menambahkan dependensi ke workspace utama untuk "menutupi" galat spike.

## 4. Apa yang belum ada (dan mengapa tidak dikerjakan sekarang)

| Belum | Alasan |
|---|---|
| Menulis (koreksi, approve) lewat WASM | keputusan akhir wajib manusia dan saat ini hanya jalur SSR yang diuji e2e; memindahkannya butuh uji baru yang membuktikan tidak ada jalan pintas |
| Hidrasi SSR | menuntut `leptos_axum`, mengganti `templates.rs`/`review.rs`, dan mengubah CSP |
| Integrasi ke biner `po-app` (`/app`) | setelah diukur; kalau tidak terbukti lebih baik, halaman SSR tetap dipakai |
| Uji otomatis untuk spike | belum ada `cargo` di lingkungan penyusunan; uji unit `rupiah`/`kelas_status` ikut terkompilasi saat `cargo test` dijalankan di laptop |
| Angka biaya | lihat §5 — sengaja **kosong**, bukan dikira-kira |

## 5. Lembar ukur (isi setelah dijalankan, jangan dikarang)

| Metrik | Cara mengukur | Hasil |
|---|---|---|
| Ukuran `.wasm` | `ls -lh spike/leptos/dist/*.wasm` | _belum diukur_ |
| Ukuran total aset | `du -sh spike/leptos/dist` | _belum diukur_ |
| Build bersih (waktu) | `cargo clean` di `spike/leptos`, lalu `/usr/bin/time -v trunk build --release` | _belum diukur_ |
| Build inkremental | ubah satu teks di `main.rs`, lalu `trunk build --release` | _belum diukur_ |
| Perilaku tanpa sesi | buka :8080 tanpa login | _harus_ menampilkan pesan "Belum masuk…" (bukan tabel kosong) |
| Jumlah baris kode | `wc -l spike/leptos/src/main.rs` | ±330 (termasuk uji) |

Angka-angka itu yang dipakai di `docs/16` §6 untuk memutuskan naik/tidak — bukan selera.

## 6. Bila dipromosikan: lima langkah yang tidak boleh dilewati

1. **CSP** — rute WASM saja mendapat `script-src 'self' 'wasm-unsafe-eval'`; catat
   pengurangan pertahanan ini di `SECURITY.md` dan BAB 6.
2. **Build** — langkah `wasm32` + `wasm-bindgen` di CI **dan** pra-build di
   `tools/demo/sidang.sh`, supaya demo sidang tetap jalan offline.
3. **Uji** — jalur `curl` tetap dipertahankan (HTML SSR), plus Playwright untuk halaman WASM
   dengan penantian hidrasi. Job `tangkapan layar` ikut disesuaikan.
4. **Human-in-the-loop** — keputusan `approved` tetap di SSR sampai ada uji yang membuktikan
   jalur WASM tidak bisa melewati pemeriksaan sesi/peran.
5. **Dokumen** — `docs/16` berubah status, `docs/02` dan `docs/04` disesuaikan, tabel status
   `README.md` diperbarui. Empat dokumen tidak boleh menyebut arsitektur berbeda.

## 7. Riwayat

| Tanggal | Peristiwa |
|---|---|
| 7 Des 2026 | Keputusan awal: SSR Axum, Leptos ditunda (`docs/16`) |
| 7 Des 2026 | Atas permintaan, spike WASM dibuat (`spike/leptos/`) beserta skrip & lembar ukur; aplikasi dan CI tidak berubah |
