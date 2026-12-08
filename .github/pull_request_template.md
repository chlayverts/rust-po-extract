## Apa yang berubah

<!-- Satu-dua kalimat. Sebutkan juga alasannya ("karena …"). -->

## Jenis perubahan

- [ ] `fix` — memperbaiki perilaku yang salah
- [ ] `feat` — kemampuan baru
- [ ] `docs` — dokumentasi saja (tanpa perubahan perilaku)
- [ ] `refactor` / `test` / `ci` — tanpa perubahan perilaku yang terlihat pengguna
- [ ] `deps` — pembaruan dependensi

## Bukti

<!-- Salin keluaran ringkas, bukan janji. Contoh:
     cargo test --workspace  → 389 lulus
     make verify-all         → ✔ semua verifikasi lulus
     Sebutkan uji baru yang membuktikan perbaikan ini. -->

## Daftar periksa

- [ ] `cargo fmt --all` dan `cargo clippy --workspace --all-targets -- -D warnings` bersih
- [ ] `cargo test --workspace` lulus
- [ ] `make verify-all` lulus
- [ ] Bila menyentuh `/api/*`: `api/openapi.yaml` diperbarui
- [ ] Bila menyentuh skema: migrasi **baru** + `db/schema.sql` ikut berubah
- [ ] Bila menyentuh keamanan: `SECURITY.md` / `docs/15` diperbarui
- [ ] Tidak ada `.env`, API key, `db/app.db`, atau `data/synthetic/` yang ikut ter-commit

## Tiga invariant repo (wajib)

- [ ] Tidak menambah jalur otomatis ke status `approved` (keputusan tetap milik manusia)
- [ ] Tidak ada `f64` di jalur nominal uang (tetap `i64` rupiah)
- [ ] Tidak mengutip angka BAB 5 dari luar `cargo run -p eval`
