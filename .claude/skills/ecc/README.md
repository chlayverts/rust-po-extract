# ECC — paket skill pihak ketiga (dipilih, bukan dipasang semua)

Lima skill dari [affaan-m/ECC](https://github.com/affaan-m/ECC) (MIT, `LICENSE` di folder
ini), diambil **verbatim** dari commit `88e768f` (2026-12-23). Berkasnya tidak disunting
supaya `git diff` terhadap upstream selalu bermakna; bila ada yang bertentangan dengan
aturan repo ini, yang menang **aturan repo** (lihat bagian terakhir).

Paket `mattpocock/skills` di `.claude/skills/engineering/` tetap menjadi rujukan utama
untuk alur kerja (tiket, TDD, review). Paket ini mengisi celah yang tidak dibahas di sana:
**kekhususan Rust, Redis, dan kebiasaan menutup pekerjaan dengan bukti.**

| Skill | Dipakai di repo ini untuk |
|---|---|
| `rust-patterns` | Menimbang ownership/`Clone`, `enum` sebagai model data, batas `trait`, dan kapan `unsafe` boleh muncul (di sini: tidak pernah) |
| `rust-testing` | Uji integrasi yang memakai layanan sungguhan (`tests/redis_sungguhan.rs`), uji async berbasis `tokio::test`, dan uji yang **melewati diri sendiri** dengan pesan jelas |
| `redis-patterns` | Pembatas login `crates/po-app/src/web/pembatas_login.rs`: kunci per-jendela, `PEXPIRE`, kunci bersama antar-replika, dan alasan tidak memakai `KEYS`/`SCAN` di jalur `/metrics` |
| `verification-loop` | Menutup pekerjaan: jalankan gerbang repo, bukan mengandalkan "sepertinya sudah benar" |
| `conventional-commit-review` | Menyusun pesan commit `tipe(lingkup): ringkasan` sebelum commit |

## Yang sengaja **tidak** dipasang

- `docker-patterns` — isinya pola Compose untuk aplikasi Node/TS; repo ini sudah punya
  `Dockerfile` multi-stage yang dijaga `tools/ci/cek_docker.py` (93 pemeriksaan) dan
  diuji lewat workflow `docker-image`. Menyalinnya akan menambah tebal tanpa menambah
  pemeriksaan.
- Sisa katalog ECC (ratusan skill: Java, Laravel, iOS, perdagangan, homelab, …) — tidak
  relevan untuk repo Rust+A SQLite ini dan hanya menambah token yang dibaca agen.

## Aturan repo yang mengalahkan skill

1. **Uang adalah `i64` rupiah**, bukan `f64`; jangan menuruti contoh yang memakai float.
2. **`approved` hanya dari tindakan manusia** di halaman review — tidak ada jalur otomatis.
3. **Jangan mengarang angka.** Hasil yang belum diukur ditulis "belum diukur"; angka
   dokumentasi diperiksa `tools/ci/cek_angka.py`, bukan dikira-kira.
4. **Pesan commit berbahasa Indonesia** (`tipe(lingkup): ringkasan`), walau skill
   `conventional-commit-review` mencontohkan bahasa Inggris.
5. Sandbox agen **tanpa** `cargo`/`rustc`: "sudah diuji" berarti lolos **CI**, bukan lolos
   di kepala.

## Memperbarui

```bash
SHA=$(gh api repos/affaan-m/ECC/commits/main -q .sha)
gh api "repos/affaan-m/ECC/contents/skills/rust-patterns/SKILL.md?ref=$SHA" -q .content \
  | base64 -d > .claude/skills/ecc/rust-patterns/SKILL.md
```

Ulangi untuk tiap skill di tabel, perbarui commit di paragraf pertama, lalu jalankan
`make verify-all`.
