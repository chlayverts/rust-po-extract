//! # po-app (pustaka)
//!
//! Sebagian besar kode aplikasi tinggal di sini, bukan di `main.rs`, dengan satu alasan
//! yang praktis: **lapisan web harus dapat diuji tanpa menjalankan proses terpisah**.
//! Uji integrasi (`tests/e2e_web.rs`) merakit router yang sama dengan `serve`, lalu
//! mengirim request HTTP sungguhan lewat `tower::ServiceExt::oneshot`. Tanpa pustaka,
//! router hanya bisa dijangkau dengan membuka port — lambat, rapuh, dan sulit dijalankan
//! di CI bersama uji lain.
//!
//! `main.rs` tetap tipis: mem-parse argumen, memuat konfigurasi, lalu memanggil fungsi
//! di sini. Dengan begitu tidak ada logika yang hanya hidup di dalam biner.

pub mod cli;
pub mod config;
pub mod doctor;
pub mod pdf_merge;
pub mod pipeline;
pub mod web;

use std::path::Path;

use po_core::confidence::Thresholds;
use po_llm::LlmProvider;
use po_ocr::OcrEngine;

pub use pipeline::{Analysis, JobOutcome, PipelineError};

/// Siapkan `AppState` web dari pool + folder unggahan.
///
/// Dipakai `serve` **dan** uji integrasi, sehingga keduanya tidak mungkin berbeda
/// konfigurasi. `ocr_engine` dan `llm_model` hanya ditampilkan di halaman status; proses
/// ekstraksi dijalankan CLI/worker, bukan di dalam request HTTP.
pub fn app_state(
    db: sqlx::SqlitePool,
    ocr_engine: impl Into<String>,
    llm_model: impl Into<String>,
    upload_dir: impl Into<String>,
) -> web::AppState {
    web::AppState::new(db, ocr_engine, llm_model, upload_dir)
}

/// Jalankan pipeline satu berkas dengan setelan default aplikasi.
///
/// "Default" di sini berarti: ambang keyakinan bawaan `po-core` dan tanggal acuan hari
/// ini — persis seperti `po-app extract` tanpa argumen tambahan. Tanggal diambil dari
/// jam lokal karena aturan V2 ("PO tidak boleh bertanggal masa depan berlebihan")
/// memang bergantung pada hari berjalan.
pub async fn run_job(
    pool: &sqlx::SqlitePool,
    file: &Path,
    ocr: &dyn OcrEngine,
    llm: &dyn LlmProvider,
) -> Result<JobOutcome, PipelineError> {
    pipeline::run_job(
        pool,
        file,
        ocr,
        llm,
        Thresholds::default(),
        chrono::Local::now().date_naive(),
    )
    .await
}
