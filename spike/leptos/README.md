# Spike antarmuka Leptos (WASM)

Pratinjau **baca-saja** daftar PO, ditulis dengan Leptos (CSR) dan dikompilasi ke
WebAssembly. Tujuannya bukan menggantikan antarmuka yang ada, melainkan **mengukur**
biayanya sebelum diputuskan (lihat [`docs/16`](../../docs/16-keputusan-web-axum-ssr.md) §6).

| | |
|---|---|
| Yang dibuktikan | JSON API `/api/*` yang sudah ada cukup untuk klien WASM; cookie sesi dari halaman SSR ikut terpakai lewat proxy satu-asal |
| Yang **tidak** ada | menulis (koreksi/approve), hidrasi SSR, integrasi ke biner `po-app`, uji e2e |
| Bagian repo | workspace sendiri — `cargo build --workspace` di akar **tidak** menyentuhnya, jadi CI tetap hijau |
| Status kompilasi | ⚠️ **belum dikompilasi** saat ditulis (sandbox tanpa `cargo`/wasm32). Jalankan langkah di bawah; kalau ada galat API Leptos, catat di `docs/progress.md` |

---

## 1. Prasyarat (sekali saja)

```bash
# toolchain + target WASM
rustup target add wasm32-unknown-unknown

# Trunk (dev server & bundler)
cargo install trunk --locked
```

Alternatif satu perintah dari akar repo (memeriksa semuanya, lalu menyalakan):

```bash
bash tools/spike/leptos.sh --pasang    # pasang target + trunk bila belum ada
bash tools/spike/leptos.sh             # jalankan `trunk serve`
```

## 2. Menyalakan

Dua terminal, karena keduanya harus hidup bersamaan:

```bash
# Terminal 1 — server aplikasi (Axum SSR + JSON API)
cargo run -p po-app -- serve                # http://localhost:3000

# Terminal 2 — pratinjau WASM (proxy /api/* ke port 3000)
cd spike/leptos
trunk serve                                 # http://localhost:8080
```

Lalu:

1. Buka **http://localhost:3000/login**, masuk sebagai staf/admin.
2. Buka **http://localhost:8080** di tab yang sama (profil peramban sama → cookie ikut).
3. Anda seharusnya melihat tabel PO; ganti filter status dan halaman tanpa muat ulang.

> **Kenapa harus login dulu di :3000?** `/api/pos` menolak pengguna anonim (itu memang
> disengaja). Cookie sesi disimpan per *host*, bukan per port, dan permintaan dari :8080
> diteruskan Trunk ke :3000 sehingga tetap terlihat satu asal. Tanpa proxy, peramban akan
> memblokirnya sebagai permintaan lintas-asal.

## 3. Yang perlu diperhatikan

- **Jangan** arahkan `BIND_ADDR` ke `0.0.0.0` hanya untuk mencoba spike ini. Cukup
  `127.0.0.1` — pratinjau ini tidak menambah kemampuan keamanan apa pun.
- Halaman SSR tetap menjadi satu-satunya jalur untuk **keputusan** (`approved` hanya oleh
  manusia) dan untuk koreksi field. Spike ini tidak mengubah data.
- Kalau `trunk` versi Anda menolak bagian `[[proxy]]` di `Trunk.toml`, jalankan:

  ```bash
  trunk serve --proxy-backend=http://127.0.0.1:3000
  ```

## 4. Kalau gagal

| Gejala | Sebab | Perbaikan |
|---|---|---|
| `error: target 'wasm32-unknown-unknown' not found` | target belum dipasang | `rustup target add wasm32-unknown-unknown` |
| `trunk: command not found` | Trunk belum dipasang | `cargo install trunk --locked` |
| Halaman kosong, konsol: `401` | belum login di :3000, atau cookie `Secure` | login di :3000 (HTTP polos → `COOKIE_SECURE` harus kosong) |
| `Failed to fetch` / diblokir CORS | proxy Trunk tidak aktif | pastikan `[[proxy]]`/`--proxy-backend` menunjuk port 3000 |
| `error[E0432]: unresolved import leptos::*` | versi Leptos berbeda | spike memakai Leptos **0.6**; jangan naikkan tanpa menyesuaikan `create_signal`/`create_resource` |
| Kompilasi lambat (> 2 menit pertama) | normal untuk WASM + LTO | build berikutnya inkremental |

## 5. Kalau ingin dipromosikan menjadi bagian aplikasi

Butuh lima perubahan yang **tidak** boleh dilewati (rincian & hitungan di `docs/16` §6):

1. **CSP**: rute WASM butuh `script-src 'self' 'wasm-unsafe-eval'` — hanya untuk rute itu.
2. **Build**: langkah `wasm32` + `wasm-bindgen` di CI dan di `tools/demo/sidang.sh`
   (demo sidang harus tetap jalan offline: artefak dipra-build, bukan dibangun saat sidang).
3. **Uji**: alur utama e2e saat ini memakai `curl` dan memeriksa HTML — untuk halaman WASM
   perlu Playwright (tunggu hidrasi), sedangkan jalur `curl` tetap dipertahankan.
4. **Keputusan tetap di SSR** sampai ada uji yang membuktikan jalur approve lewat WASM
   tidak bisa melewati `human-in-the-loop`.
5. **Dokumen**: `docs/16` berubah status (dari *ditunda* → *dipromosikan*), plus `docs/02`,
   `docs/04`, dan tabel status di `README.md` — jangan biarkan empat dokumen berbeda klaim.
