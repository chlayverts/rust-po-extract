# AGENTS.md

Panduan untuk agen koding (Claude Code, Codex, Copilot, Cursor, dan sejenisnya) yang
bekerja di repo skripsi ini. Isinya hanya hal yang **tidak bisa disimpulkan** dari membaca
kode: aturan main, batas yang tidak boleh dilanggar, dan ke mana harus mencari.

## Konteks proyek

Skripsi: **sistem ekstraksi Purchase Order** dari PDF/gambar (OCR → LLM → validasi →
review web). Rust + Axum + SQLite, 7 crate di `crates/`, UI SSR tanpa framework frontend.

Empat hal yang wajib dipahami sebelum mengubah apa pun:

1. **Human-in-the-loop bukan hiasan.** Hasil mesin masuk database sebagai `auto_accepted`
   atau `needs_review`. Status `approved` **hanya** boleh dihasilkan tindakan manusia di
   halaman review. Jangan pernah menambahkan jalur otomatis ke `approved`.
2. **Uang adalah `i64` rupiah**, bukan float. Lihat `crates/po-core/src/money.rs`.
3. **Angka BAB 5 harus berasal dari `cargo run -p eval`.** Pratinjau Python
   (`eval/report_preview.md`) **bukan** hasil resmi dan tidak boleh dikutip sebagai hasil.
4. **Jangan mengarang angka, hasil, atau kutipan.** Kalau belum diukur, tulis "belum
   diukur" di bagian keterbatasan. Itu jawaban yang sah.

## Perintah yang sering dipakai

```bash
make verify-all        # semua pemeriksaan yang tidak butuh toolchain Rust (termasuk berkas deploy)
make demo              # siapkan + jalankan demo sidang (OCR/LLM mock, tanpa internet)
make bab5              # bangkitkan docs/bab5/ dari eval/
make dataset           # 200 dokumen sintetis (butuh Pillow + reportlab)
cargo test --workspace # uji Rust (butuh toolchain; tidak tersedia di sandbox)
```

## Batas lingkungan

- Sandbox agen **tidak** punya `cargo`/`rustc`. Verifikasi Rust dilakukan lewat CI
  (GitHub Actions): workflow `rust-ci` — build+test, lint penasihat, verify-all, e2e web,
  tangkapan layar, `eval-mock` (dispatch `simpan_eval=true`), dan `kunci-dependensi`
  (dispatch `simpan_lock=true`, satu-satunya cara membuat `Cargo.lock`); workflow
  `docker-image` — membangun image produksi dan mengujinya lewat compose. Jangan
  mengaku "sudah diuji" untuk hal yang hanya lolos di kepala.
- Log job CI **tidak** bisa diunduh dari sandbox ini. Pakai anotasi check-run
  (`::notice`/`::warning` dari skrip) untuk melihat apa yang terjadi di dalam CI.
- Venv di `/tmp` tidak bertahan antar sesi; buat ulang bila perlu.
- Setelah sesi panjang, `git log` lokal bisa kembali ke commit awal walau berkas kerja
  masih benar. Pulihkan dengan `git fetch` lalu bandingkan dengan
  `origin/arena/...` — jangan `git reset` buta.

## Konvensi kode yang sudah ditegakkan

- Komentar menjelaskan **mengapa**, bukan apa. Setiap perbaikan bug menyebutkan gejala
  yang pernah terjadi; tanpa itu, perubahan yang sama akan diulang orang lain.
- Pesan commit berbahasa Indonesia, bentuk `tipe(lingkup): ringkasan`, isi menjelaskan
  sebab dan akibat — bukan daftar berkas.
- Uji e2e memeriksa **markup**; tangkapan layar memeriksa **hasil render**. Dua kelas
  kesalahan berbeda; tombol tanpa label lolos semua uji markup.

## Agent skills

Kumpulan skill dari [mattpocock/skills](https://github.com/mattpocock/skills) ada di
`.claude/skills/engineering/` dan `.claude/skills/productivity/` (20 + 7 skill,
disinkronkan ke upstream v1.3.2 commit `3e16bfa` pada 2026-12-07). Dipakai lewat `/nama-skill`. Kategori `in-progress/` (belum stabil) dan
`misc/` (beku, tidak dipelihara) dari upstream sengaja tidak dipasang; `docs/agents/`
sudah identik dengan template upstream terbaru sehingga tidak perlu di-refresh.

**Paket kedua: ECC** (`.claude/skills/ecc/`, 5 skill, upstream
[affaan-m/ECC](https://github.com/affaan-m/ECC) MIT commit `88e768f`, 2026-12-23).
Diambil **verbatim** — jangan menyunting isinya, cukup perbarui dari upstream (perintahnya
di `.claude/skills/ecc/README.md`). Isinya mengisi celah yang tidak dibahas paket
engineering: `rust-patterns`, `rust-testing`, `redis-patterns` (dipakai untuk
`pembatas_login.rs`), `verification-loop`, `conventional-commit-review`. Yang **tidak**
diambil dan alasannya juga dicatat di README itu (`docker-patterns` — repo sudah punya
`cek_docker.py` dengan 93 pemeriksaan).

Bila skill bertentangan dengan berkas ini, **berkas ini yang menang**: uang `i64`,
`approved` hanya dari manusia, tanpa angka karangan, commit berbahasa Indonesia.

### Issue tracker

Isu dan spesifikasi hidup sebagai GitHub Issues di repo ini (`gh` CLI). Lihat
`docs/agents/issue-tracker.md`.

### Triage labels

Lima peran triage memakai label bernama sama dengan perannya. Lihat
`docs/agents/triage-labels.md`.

### Domain docs

Satu konteks: `GLOSSARY.md` di akar repo + `docs/adr/` untuk keputusan arsitektur. Lihat
`docs/agents/domain.md`. Keduanya dibuat **saat benar-benar butuh**, bukan di muka.

## Skill yang paling relevan untuk repo ini

| Skill | Kapan dipakai di sini |
|---|---|
| `/diagnosing-bugs` | Ada perilaku aneh yang belum jelas sebabnya (mis. halaman review kosong) |
| `/tdd` | Menambah aturan validasi V1–V8 atau parser baru |
| `/code-review` | Sebelum merge: periksa diff terhadap standar repo + maksud tiket |
| `/writing-for-agents` | Menulis ulang `docs/` agar mudah dibaca agen berikutnya |
| `/retro` | Setelah satu fase selesai, untuk menangkap pelajaran |
| `/verification-loop` | Sebelum bilang "selesai": jalankan `make verify-all` + gerbang CI, bukan menebak |
| `/rust-testing` | Menulis uji integrasi yang butuh layanan sungguhan (Redis, web) |
| `/redis-patterns` | Mengubah pembatas login atau apa pun yang menyentuh `REDIS_URL` |

Jangan menjalankan `/setup-matt-pocock-skills` lagi: konfigurasi per-repo sudah ditulis
(`docs/agents/`, label triage, blok di atas). Jalankan ulang hanya bila ingin mengganti
issue tracker.
