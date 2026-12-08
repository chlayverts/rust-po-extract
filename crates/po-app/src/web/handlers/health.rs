//! Pemeriksaan kesehatan server.

use axum::extract::State;
use axum::Json;

use crate::web::handlers::status_layanan;
use crate::web::AppState;

/// `GET /healthz` — dipakai skrip penyebaran/skripsi dan HEALTHCHECK Docker.
///
/// Isinya identik dengan `/api/health` karena keduanya memanggil `status_layanan`;
/// yang berbeda hanya jalurnya (HTML/umum vs JSON API).
pub async fn healthz(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(status_layanan(&state).await)
}
