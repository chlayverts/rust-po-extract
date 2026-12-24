# 16 — Keputusan: lapisan web Axum 0.7 (SSR + JSON API), Leptos ditunda

**Status:** diterima dan berlaku (7 Desember 2026).
**Menggantikan:** bagian antarmuka di `docs/02` §1/§3 dan `docs/04` §5 yang masih menyebut
Leptos sebagai pilihan. Kedua dokumen itu sudah disesuaikan dengan keputusan ini.

---

## 1. Keputusan

| Aspek | Isi |
|---|---|
| Framework web | **Axum 0.7** (`0.7.9` terpasang di `Cargo.lock`) |
| Cara menyajikan halaman | **SSR**: HTML dibangun di server oleh fungsi Rust di `crates/po-app/src/web/templates.rs` |
| Kontrak mesin-ke-mesin | **JSON API** `/api/*` (`stats`, `pos`, `pos/:id`, `pos/:id/review`, `health`) |
| JavaScript di peramban | **nol** — tidak ada `.js`, `.wasm`, `package.json`, atau `node_modules` |
| Leptos / WASM | **ditunda ke tahap berikutnya** (bagian 6 dokumen ini) |

Kalimat untuk BAB 3/4: *"Antarmuka dibangun dengan Axum 0.7 sebagai server-rendered HTML
disertai JSON API; antarmuka reaktif berbasis WebAssembly (Leptos) tidak dipakai pada tahap
ini, dan ditunda dengan pemicu serta rencana yang tercatat."*

## 2. Apa yang benar-benar ada di repo

| Berkas | Isi | Ukuran |
|---|---|---|
| `crates/po-app/src/web/templates.rs` | `esc()`, `layout()`, badge status/prioritas/confidence, halaman galat | 256 baris |
| `crates/po-app/src/web/handlers/*.rs` | 10 handler: dashboard, auth, PO list/detail/document, review, upload, api, health | ~3.500 baris |
| `crates/po-app/static/app.css` | satu-satunya aset statis | 339 baris |
| `crates/po-app/tests/e2e_web.rs` + `tools/e2e/smoke.sh` | 15 uji lewat `curl`, memeriksa **isi HTML** | — |

Rute yang hidup hari ini (dari `web/mod.rs`):

```
GET  /                      dasbor
GET/POST /login, POST /logout
GET  /po, /po/:id, /po/:id/review
POST /po/:id/review         simpan koreksi (human-in-the-loop)
POST /po/:id/approve        keputusan akhir — hanya peran manusia
GET  /po/:id/document       berkas asli + kotak bbox
GET/POST /upload
GET  /healthz
GET  /metrics               metrik teks (tanpa sesi; batasi di proxy)
GET  /api/health|stats|pos|pos/:id , POST /api/pos/:id/review
```

Tidak ada `/suppliers`, `/settings`, atau `/po/new` — ketiganya masih rencana (lihat `docs/02` §5
yang kini menandai statusnya).

## 3. Alasan memilih SSR lebih dulu

1. **Bukti human-in-the-loop harus bisa dibuka tanpa asumsi.** Formulir HTML murni bekerja
   walau JavaScript gagal, diblokir penguji, atau peramban di ruang sidang berbeda versi.
   Justru inti penilaian (koreksi field + Approve/Reject) tidak boleh bergantung pada hidrasi.
2. **CSP tetap ketat.** Server hanya memakai `script-src 'none'`; tidak perlu
   `'wasm-unsafe-eval'` yang wajib ada agar WebAssembly dapat dikompilasi peramban. Untuk
   aplikasi yang memegang nilai PO, ini pengurangan permukaan serangan yang nyata dan bisa
   dikutip di BAB 6.
3. **Uji murah dan deterministik.** 15 uji e2e berjalan dengan `curl` di dalam CI tanpa
   peramban headless — cepat, stabil, dan bisa dijalankan di mesin tanpa GPU.
4. **Demo offline tanpa langkah build tambahan.** `bash tools/demo/sidang.sh` hanya butuh
   biner Rust; tidak ada `trunk`/`wasm-bindgen` yang harus berhasil di laptop H-1.
5. **Tidak ada angka BAB 5 yang bergantung pada frontend.** E1–E7 mengukur ekstraksi,
   normalisasi, prioritas, dan performa server. Mengganti cara menyajikan HTML tidak
   mengubah satu pun metrik yang dievaluasi.

## 4. Alternatif yang ditolak (dengan biayanya)

| Alternatif | Yang harus berubah | Perkiraan | Dititik-beratkan karena |
|---|---|---|---|
| **Leptos versi SSR** (tanpa WASM) | `templates.rs` + `review.rs` (1.020 baris) ditulis ulang jadi komponen; uji yang memeriksa string HTML disesuaikan | 1–2 minggu | Hasil visual hampir identik, escape otomatis menggantikan `esc()` manual — keuntungan kecil dibanding risiko regresi pada alur yang sudah hijau |
| **Leptos CSR/WASM** (SPA atau islands) | CSP `'wasm-unsafe-eval'`; target `wasm32-unknown-unknown` + `trunk` + `wasm-bindgen-cli`; 15 uji e2e pindah ke Playwright; WASM harus dipra-build untuk demo offline; image & waktu CI bertambah | 2–3 minggu | Melonggarkan CSP dan menambah dependensi build demi keuntungan yang tidak masuk penilaian |
| HTMX / vanilla JS | satu berkas JS + nonce CSP | < 1 hari | **Boleh**, dan jalur termurah bila tujuannya interaksi (lihat pagar di §5) |

## 5. Pagar yang tidak boleh dilanggar saat menambah UI

1. Setiap nilai dari database, form, atau OCR **wajib** melewati `esc()` — termasuk di dalam
   atribut dan URL. Tidak ada pengecualian.
2. `Content-Security-Policy` tidak boleh mendapat `'unsafe-eval'`/`'wasm-unsafe-eval'` tanpa
   pembaruan dokumen ini dan catatan risiko di `SECURITY.md`.
3. Uji e2e wajib tetap bisa dijalankan **tanpa** peramban headless (minimal satu jalur
   `curl` yang menutup alur login → unggah → review → approve).
4. JSON API `/api/*` adalah kontrak stabil: bila nanti ada klien WASM, ia memakai rute yang
   sama, bukan rute baru yang hanya dipakai frontend.
5. Jika JS ditambahkan, ia harus bersifat *progressive enhancement*: halaman tetap berfungsi
   penuh ketika JS mati.

## 6. Tahap berikutnya: kapan Leptos ditinjau ulang

Leptos **bukan** dibatalkan, melainkan ditunda dengan pemicu eksplisit. Buka kembali
keputusan ini bila salah satu terpenuhi:

- **(a)** Ada kebutuhan interaksi yang tidak dapat diselesaikan JS < 100 baris (mis. penyuntingan
  bbox langsung di atas gambar dengan drag).
- **(b)** Penguji secara eksplisit meminta bukti adopsi Rust di sisi klien (WASM).
- **(c)** Tersedia ≥ 2 minggu kerja tanpa mengorbankan jadwal BAB 5 dan uji coba.

Bila salah satu terpenuhi, urutannya:

1. **Spike satu halaman** (`/po` sebagai daftar) dalam Leptos SSR; ukur baris kode, waktu build
   CI, dan ukuran HTML sebelum/sesudah. Keputusan naik/tidak berdasarkan angka itu.
   **Sudah tersedia:** `spike/leptos/` (Leptos 0.6 CSR, baca-saja) beserta lembar ukur di
   [`docs/17`](17-spike-leptos-wasm.md). Spike itu berjalan di luar workspace utama, jadi
   aplikasi dan CI tidak berubah sampai angkanya diputuskan.
2. Bila lanjut ke WASM: tambahkan `wasm-unsafe-eval` **hanya** untuk rute yang memakai WASM,
   pindahkan uji e2e alur utama ke Playwright, dan tambahkan langkah pra-build WASM di CI
   **serta** di `tools/demo/sidang.sh`.
3. Perbarui dokumen ini (status → *digantikan*) dan `docs/02`, `docs/04`, `README.md`
   sekaligus — jangan biarkan tiga dokumen menyebut arsitektur yang berbeda.

## 7. Riwayat singkat

| Tanggal | Peristiwa |
|---|---|
| Awal proyek | `docs/02`/`docs/04` merancang Leptos 0.6 (SSR + hydrate) sebagai frontend |
| Implementasi | Yang dibangun adalah Axum + HTML server-rendered; Leptos tidak pernah masuk `Cargo.toml` |
| 7 Des 2026 | Keputusan dicatat di sini; `docs/02`, `docs/04`, `README.md` diselaraskan agar tidak ada klaim ganda |
| 7 Des 2026 | Spike WASM dibuat (`spike/leptos/`, `docs/17`) — masih di luar aplikasi; keputusan tetap **ditunda** sampai lembar ukur terisi |
