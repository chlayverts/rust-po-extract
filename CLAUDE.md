# CLAUDE.md

Petunjuk proyek ada di **AGENTS.md** — baca itu lebih dulu, termasuk bagian
`## Agent skills` (issue tracker, label triage, dan letak dokumen domain).

Dua aturan yang paling sering dilanggar, jadi diulang di sini:

1. Jangan menambah jalur otomatis ke status `approved`. Persetujuan hanya dari manusia.
2. Jangan mengutip angka pratinjau Python sebagai hasil penelitian. Hasil resmi dari
   `cargo run -p eval`.

Pemeriksaan cepat sebelum mengaku selesai: `make verify-all` (tanpa Rust) dan, bila
menyentuh Rust, tunggu 5 job CI hijau untuk commit itu.
