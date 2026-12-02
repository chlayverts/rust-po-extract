# Log Progres

Catat setiap sesi kerja. Berkas ini adalah bahan mentah **BAB 4 (Implementasi)** — tanggal,
keputusan, masalah, dan solusinya. Jangan dihapus.

Format singkat:

```
## YYYY-MM-DD — <judul singkat>
- Dilakukan: ...
- Keputusan: ... (alasan)
- Masalah: ... (cara mengatasi)
- Selanjutnya: ...
```

---

## 2026-12-02 — Perencanaan & dokumen awal
- Dilakukan: membaca SK judul (PDF), menyusun dokumen penjelasan judul, arsitektur,
  skema data & validasi, panduan implementasi Rust, timeline 16 minggu, rencana evaluasi,
  DDL database, dan 2 versi prompt ekstraksi.
- Keputusan:
  - Stack: Rust + Axum + Leptos (SSR), OCR Tesseract lokal, LLM cloud via trait `LlmProvider`.
  - Uang disimpan sebagai integer rupiah (`i64`), bukan `f64`.
  - Hasil LLM tidak pernah langsung masuk DB — wajib lewat validasi V1–V8 + review manusia.
- Masalah: sandbox tidak punya toolchain Rust & tidak bisa akses crates.io → kode belum
  dapat dikompilasi di sini; `cargo check` harus dijalankan di laptop.
- Selanjutnya:
  1. Setujui scope & batasan (docs/01 §6) dengan pembimbing.
  2. Kumpulkan 30 PO + ground truth.
  3. Pasang Rust + Tesseract + API key, lalu mulai Fase A (docs/05 §3).
