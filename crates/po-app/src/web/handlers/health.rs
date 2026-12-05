//! Pemeriksaan kesehatan server.

use axum::extract::State;
use axum::Json;
use serde_json::json;

use crate::web::AppState;

/// `GET /healthz` — dipakai skrip penyebaran/skripsi untuk memastikan server hidup.
pub async fn healthz(State(state): State<AppState>) -> Json<serde_json::Value> {
    // Query ringan: jangan pernah membuat health check yang bisa menggantung.
    let db_ok = sqlx::query_as::<_, (i64,)>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    Json(json!({
        "status": if db_ok { "ok" } else { "degraded" },
        "database": db_ok,
        "ocr_engine": state.ocr_engine,
        "llm_model": state.llm_model,
        "version": env!("CARGO_PKG_VERSION"),
    }))
}
