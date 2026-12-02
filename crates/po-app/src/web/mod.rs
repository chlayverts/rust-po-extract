//! Lapisan web: SSR (server-side rendering) + JSON API.
//!
//! ## Mengapa SSR, bukan SPA di awal
//!
//! Halaman inti sistem ini — `/po/:id/review` — pada dasarnya adalah **formulir**:
//! tabel item yang bisa dikoreksi, ditambah tombol setujui/tolak. SSR menghasilkan
//! halaman yang tetap berfungsi tanpa JavaScript, lebih mudah diaudit, dan tidak
//! menduplikasi logika validasi di dua tempat.
//!
//! JSON API (`/api/*`) disediakan berdampingan agar antarmuka Leptos (WebAssembly) dapat
//! dikembangkan di atas kontrak yang sama tanpa menulis ulang backend.

pub mod auth_mw;
pub mod handlers;
pub mod server;
pub mod templates;

pub use handlers::WebError;

use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

/// Status bersama untuk seluruh handler (`Clone` murah: pool & string kecil).
#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::SqlitePool,
    /// Konfigurasi jalur LLM/OCR hanya untuk halaman status; ekstraksi dijalankan
    /// lewat CLI/worker, bukan dari request web (proses panjang tidak boleh menahan
    /// koneksi HTTP).
    pub ocr_engine: String,
    pub llm_model: String,
    /// Folder tempat berkas unggahan disimpan sebelum diekstraksi.
    pub upload_dir: String,
}

impl AppState {
    pub fn new(
        db: sqlx::SqlitePool,
        ocr_engine: impl Into<String>,
        llm_model: impl Into<String>,
        upload_dir: impl Into<String>,
    ) -> Self {
        Self {
            db,
            ocr_engine: ocr_engine.into(),
            llm_model: llm_model.into(),
            upload_dir: upload_dir.into(),
        }
    }

    pub fn uploads(&self) -> &str {
        &self.upload_dir
    }

    /// Petunjuk perintah lanjutan setelah unggah. Dikembalikan sebagai `Option` agar
    /// halaman tidak menampilkan perintah yang tidak relevan.
    pub fn pending_queue_hint(&self) -> Option<String> {
        Some(format!(
            "po-app extract {}/<berkas>.pdf",
            self.upload_dir.trim_end_matches('/')
        ))
    }
}

/// Bangun router lengkap.
pub fn router(state: AppState) -> Router {
    Router::new()
        // --- halaman (SSR) ---
        .route("/", get(handlers::dashboard::dashboard))
        .route("/login", get(handlers::auth::login_form).post(handlers::auth::login_submit))
        .route("/logout", post(handlers::auth::logout))
        .route("/po", get(handlers::po_list::po_list))
        .route("/po/:id", get(handlers::po_detail::po_detail))
        .route("/po/:id/review", get(handlers::review::review_form).post(handlers::review::review_submit))
        // Pratinjau dokumen: halaman review menampilkannya di panel kiri.
        .route("/po/:id/document", get(handlers::document::po_document))
        .route(
            "/po/:id/document/download",
            get(handlers::document::po_document_download),
        )
        .route("/po/:id/approve", post(handlers::review::approve))
        .route("/upload", get(handlers::upload::upload_form).post(handlers::upload::upload_submit))
        .route("/healthz", get(handlers::health::healthz))
        // --- JSON API (untuk Leptos / integrasi) ---
        .route("/api/stats", get(handlers::api::stats))
        .route("/api/pos", get(handlers::api::list_pos))
        .route("/api/pos/:id", get(handlers::api::get_po))
        .route("/api/pos/:id/review", post(handlers::api::submit_review))
        .route("/api/health", get(handlers::api::health))
        .nest_service("/static", ServeDir::new("crates/po-app/static"))
        .layer(TraceLayer::new_for_http())
        // Middleware sesi dijalankan untuk semua rute agar handler dapat membaca
        // `Extension<Session>`; penolakan akses terjadi di dalam handler.
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_mw::load_session,
        ))
        .with_state(state)
}
