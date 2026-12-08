# 05 — Rencana Kerja (Roadmap, Timeline, Risiko)

## 1. Prinsip Eksekusi

1. **Vertical slice dulu, bukan horizontal.** Jangan bangun semua halaman lalu semua backend.
   Selesaikan satu jalur: upload 1 file → OCR → LLM → validasi → simpan → review → approve.
   Setelah jalur itu hidup, baru melebar (banyak file, peran user, statistik).
2. **Dataset duluan, model belakangan.** Kumpulkan 30–50 PO (asli dianonimkan / PO buatan sendiri)
   dengan ground truth JSON **sebelum** tuning prompt. Tanpa ini, BAB 5 tidak bisa dikerjakan
   dan progres terasa "maju tapi tidak tahu benar/salah".
3. **Setiap minggu harus ada yang bisa ditunjukkan** (screenshot / video 30 detik).
   Bimbingan jadi jauh lebih mudah kalau ada artefak.
4. **Batas waktu sama pentingnya dengan fitur.** Fitur yang tidak selesai dipindah ke "Saran
   Pengembangan" di BAB 6 — itu sah dan normal.

## 2. Timeline 16 Minggu (± 4 bulan, Semester 7 → 8)

Asumsi: 12–18 jam efektif per minggu. Sesuaikan dengan jadwal nyata.

| Minggu | Fokus | Deliverable | Definisi Selesai (DoD) |
|---|---|---|---|
| **1** | Finalisasi rencana | Dokumen ini + `docs/01`–`03` disetujui dosen | Dosen setuju scope & batasan |
| **2** | Studi literatur | Matriks 15 jurnal (metode, dataset, hasil, celah) | BAB 2 kerangka + minimal 10 referensi |
| **3** | Pengumpulan data | **dataset sintetis 54 PO** (✅ dibuat) + 20–30 PO asli dianonimkan | Ground truth tervalidasi (`tools/dataset/verify.py` lulus) |
| **4** | Fondasi Rust | Workspace jalan, `po-core` (money/date/normalisasi) + unit test | `cargo test` hijau, coverage normalisasi ≥ 80% |
| **5** | OCR | `po-ocr` (Tesseract) + halaman uji OCR | Bisa mencetak teks + confidence dari 1 gambar |
| **6** | LLM + prompt v1 | `po-llm` (trait + OpenAI + Mock), prompt v1 | 1 PO → JSON valid; demo CLI |
| **7** | Validasi & confidence | `validate.rs` V1–V8 + scorer + test | Semua aturan punya test (termasuk kasus gagal) |
| **8** | DB & penyimpanan | `po-db`, migrasi, repository, file storage | Simpan job + field + audit ke SQLite |
| **9** | Web dasar | Login, layout, daftar PO, upload | Upload dari browser → job tercatat |
| **10** | Halaman review (inti) | `/po/:id/review`: badge confidence, koreksi, approve | Operator bisa approve PO end-to-end |
| **11** | Eksperimen OCR/LLM | Bandingkan: prompt v1 vs v2, 2 model, param preprocessing | Tabel hasil eksperimen awal |
| **12** | Evaluasi akurasi | `eval` + `metrics.csv` | Precision/recall/F1 per field terhitung |
| **13** | Penyempurnaan & stabilitas | Error handling, loading state, RBAC, validasi input | Tidak ada panic di 20 uji coba acak |
| **14** | Pengujian pengguna | Uji SUS / wawancara 5 responden + ukur waktu input | Data SUS + tabel perbandingan waktu manual vs sistem |
| **15** | Penulisan BAB 4–5 | Draft implementasi + hasil (tabel & grafik) | Draft lengkap ke pembimbing |
| **16** | Revisi & persiapan sidang | Perbaikan, slide, skrip demo, video cadangan | Demo luring berjalan tanpa internet (mode Mock) |

### Milestone kritis (jangan digeser)

- **M6 (minggu 6):** satu PO berhasil jadi JSON. *Kalau ini gagal, seluruh jadwal bergeser —
  segera sederhanakan (batasi field, pakai 1 halaman per PO).*
- **M10 (minggu 10):** jalur end-to-end di browser. Ini titik "sudah ada sistem".
- **M12 (minggu 12):** angka akurasi pertama keluar. Setelah ini hanya penyempurnaan + tulisan.

## 3. Urutan Pengerjaan Teknis (ticket-level)

Kerjakan berurutan; tanda ✅ = bisa dicentang saat selesai.

**Fase A — Fondasi** (✅ selesai: A1–A5)
- [x] A1 `cargo` workspace + `.gitignore` + `rust-toolchain.toml`
- [x] A2 tipe `Rupiah` + `parse_rupiah` + 20 test kasus (termasuk `1.250.000,00`, `Rp 1.250.000,-`, `1,250,000.00`)
- [x] A3 parser tanggal Indonesia (`20 November 2026`, `20/11/2026`, `20-11-2026`)
- [x] A4 normalisasi NPWP, nomor PO, nama supplier + test
- [x] A5 `RawExtraction` (serde) + fixture JSON contoh

**Fase B — Ekstraksi** (✅ selesai: B1–B6)
- [x] B1 `po-ocr`: trait + TesseractEngine + `spawn_blocking`
- [x] B2 `po-ocr`: MockEngine (baca teks dari file `.txt` pendamping) untuk test
- [x] B3 `po-llm`: trait + MockProvider + fixture
- [x] B4 `po-llm`: OpenAiProvider + Gemini + retry + timeout + penanganan error
- [x] B5 prompt v1 (`prompts/extract_v1.md`) + prompt v2 + loader bertemplate
- [x] B6 `po-core::validate` V1–V8 + confidence scorer + test (kasus lolos & gagal)

**Fase C — Sistem** (C1–C8 ✅)
- [x] C1 migrasi SQL (`migrations/0001_init.sql`) dari `db/schema.sql`
- [x] C2 `po-db`: repository PO, item, job, field, audit, supplier
- [x] C3 pipeline orchestrator: `queued → ocr → extracting → validating → needs_review/auto_accepted`
- [x] C4 Axum: config env, tracing, error type `WebError`, auth sesi server-side + argon2id
- [x] C5 RBAC (staf vs admin vs pimpinan) — crate `po-auth`
- [x] C6 halaman: login, dashboard, daftar PO, upload, review, detail — lihat `docs/09`
- [x] C7 penyimpanan berkas + SHA-256 + cegah duplikat (nama simpan = hash; lampiran tercatat)
- [x] C8 pencocokan supplier (NPWP → fuzzy) — `po-core::supplier_match` + unit test

**Fase D — Evaluasi & Penulisan** (D1, D2, D6 ✅ kode; D3–D5 perlu data & pengguna)

- [x] D1 biner `eval` → `metrics.csv` + `report.md` + `details.csv`
- [x] D2 harness eksperimen E0–E6b: `eval run|compare|calibrate|robustness|experiments`,
      manifest per percobaan + tafsir otomatis (lihat `docs/10`)
- [ ] D3 kalibrasi bobot confidence (sebelum vs sesudah) — kerangka siap:
      `eval calibrate` menyapu ambang **memakai fungsi skor yang sama dengan produksi**
      (`po_core::confidence::score_document_fields`); yang kurang hanya data LLM sungguhan
- [ ] D4 uji SUS + ukur waktu input manual vs sistem — butuh responden
  → prosedur lengkapnya: `docs/19-lembar-kerja-pilot.md`; periksa CSV dengan `make d4-cek`
- [ ] D5 tabel & grafik BAB 5, screenshot bab 4 — butuh hasil D2–D4
- [x] D6 pratinjau dokumen + antrean unggahan + uji ketahanan E6b
      (cadangan demo: `eval robustness` berjalan tanpa API key sama sekali)

## 4. Rencana Pengujian (ringkas — detail di `docs/06`)

| Jenis | Alat | Target |
|---|---|---|
| Unit test domain | `cargo test -p po-core` | ≥ 80% coverage, semua aturan V1–V8 punya kasus gagal |
| Integration test pipeline | Mock OCR + Mock LLM | Deterministik, jalan di CI tanpa API key |
| Evaluasi akurasi | `eval` + ground truth | F1 ≥ 0.85 untuk field kunci (po_number, total, tanggal) |
| Uji ketahanan | 10 berkas buruk (buram, miring, kosong, PDF terenkripsi) | Sistem tidak crash, pesan error jelas |
| Uji pengguna | SUS (10 pertanyaan) | Skor ≥ 70 (kategori "acceptable") |

## 5. Risiko & Mitigasi

| Risiko | Dampak | Kemungkinan | Mitigasi |
|---|---|---|---|
| Akurasi OCR Tesseract buruk pada tabel PO | Tinggi | Tinggi | Preprocessing (deskew, threshold), crop tabel per kolom, batasi 1 tabel/halaman; siapkan skenario "OCR+LLM multimodal" sebagai pembanding |
| LLM mengembalikan JSON tidak valid / halusinasi | Tinggi | Sedang | JSON mode, temperature 0, repair prompt 1x, validasi aritmatika, `null` bukan tebakan |
| API key / kuota habis saat sidang | Tinggi | Sedang | Mode `mock` + video demo + screenshot cadangan; cache hasil ekstraksi |
| Biaya API membengkak saat eksperimen | Sedang | Sedang | Batasi 1 model murah untuk iterasi, model bagus hanya untuk final; catat `tokens_used` |
| Kompleksitas frontend (Leptos SSR/hydrate) menyita waktu | ~~Tinggi~~ **selesai** | — | Dihindari: lapisan UI dibangun sebagai SSR Axum tanpa JS/WASM (`docs/16`); pipeline tetap sama bila kelak ditinjau ulang |
| `leptess`/Tesseract sulit di-build di Windows | Sedang | Sedang | Dokumentasikan instalasi (vcpkg/msys2) atau gunakan WSL2/Docker; sediakan `MockOcr` |
| Data PO asli mengandung rahasia | Sedang | Sedang | Anonimkan (nama vendor/angka diubah), atau pakai PO buatan sendiri; cantumkan di batasan |
| Kehabisan waktu penulisan | Tinggi | Sedang | Mulai BAB 4–5 di minggu 13, jangan menunggu kode "sempurna" |

## 6. Definition of Done (per fitur)

Sebuah fitur dianggap selesai jika:
1. Ada test (unit atau integrasi) — kecuali murni UI.
2. Bisa didemokan dari browser, bukan hanya lewat `curl`.
3. Tidak ada `unwrap()` pada jalur yang bisa gagal karena input pengguna.
4. Ada catatan singkat di `docs/progress.md` (apa, kenapa, tanggal) → bahan BAB 4.
5. Screenshot/video pendek tersimpan untuk lampiran skripsi.

## 7. Pembagian Waktu Realistis

- 45% implementasi, 25% eksperimen & evaluasi, 25% penulisan, 5% buffer.
- **Jangan** 90% coding lalu panik menulis. Eksperimen & tulisan berjalan paralel dari minggu 11.
