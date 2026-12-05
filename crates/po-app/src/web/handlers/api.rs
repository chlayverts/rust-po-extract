//! JSON API — kontrak data untuk antarmuka Leptos (WASM) dan integrasi lain.
//!
//! Kontrak ini sengaja dibuat **stabil dan kecil**: satu endpoint daftar, satu detail,
//! satu kirim tinjauan. Semua field bernilai uang dikirim sebagai integer rupiah
//! (bukan string terformat) agar klien tidak perlu menebak format.
//!
//! Setiap endpoint yang mengubah data mewajibkan sesi dengan hak tulis — sama seperti
//! halaman HTML. Tidak ada jalur "API khusus" yang melewati otorisasi.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::web::auth_mw::CurrentUser;
use crate::web::handlers::{parse_id, WebError};
use crate::web::AppState;

/// Bungkus galat web menjadi JSON (bukan halaman HTML).
fn json_error(e: WebError) -> Response {
    let body = json!({
        "error": e.title(),
        "message": e.public_detail(),
        "status": e.status().as_u16(),
    });
    (e.status(), Json(body)).into_response()
}

/// `GET /api/health`
pub async fn health(State(state): State<AppState>) -> Json<Value> {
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

/// `GET /api/stats`
pub async fn stats(State(state): State<AppState>, CurrentUser(sess): CurrentUser) -> Response {
    if sess.is_none() {
        return json_error(WebError::Unauthorized);
    }
    match po_db::repo::dashboard_stats(&state.db).await {
        Ok(s) => Json(json!({
            "total_po": s.total_po,
            "total_value": s.total_value,
            "needs_review": s.needs_review,
            "auto_accepted": s.auto_accepted,
            "approved": s.approved,
            "failed_jobs": s.failed_jobs,
            "mean_confidence": s.mean_confidence,
            "audit_corrections": s.audit_corrections,
            "audit_accepted": s.audit_accepted,
        }))
        .into_response(),
        Err(e) => json_error(WebError::from(e)),
    }
}

/// `GET /api/pos?status=&priority=&q=&page=&per_page=`
///
/// `priority=urgent|normal` menyaring satu tingkat. Ini **bukan** kosmetik: daftar sudah
/// diurutkan mendesak-dulu, tetapi tanpa filter klien tetap harus menarik semua halaman
/// untuk menemukan dokumen mendesak — persis masalah yang ingin dihilangkan fitur ini.
pub async fn list_pos(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
    CurrentUser(sess): CurrentUser,
) -> Response {
    // Kontrak JSON ini untuk antarmuka Leptos, bukan API publik: data PO hanya untuk
    // pengguna yang sudah masuk. (Halaman HTML-nya juga sudah menolak anonim.)
    if sess.is_none() {
        return json_error(WebError::Unauthorized);
    }
    let page = params
        .get("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p >= 1)
        .unwrap_or(1);
    // Batas atas per_page mencegah klien meminta seluruh tabel sekaligus.
    let per_page = params
        .get("per_page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p >= 1 && *p <= 100)
        .unwrap_or(20);

    let status = params
        .get("status")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let search = params
        .get("q")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    // Nilai prioritas yang tidak dikenal diabaikan (bukan 400): klien lama yang mengirim
    // `priority=` kosong tetap mendapat daftar, sama seperti halaman HTML.
    let priority = params
        .get("priority")
        .map(|s| s.trim().to_lowercase())
        .and_then(|s| po_core::Priority::parse(&s));

    let mut filter = po_db::repo::PoFilter::page(page, per_page);
    filter.status = status;
    filter.search = search;
    filter.priority = priority;

    let count_filter = po_db::repo::PoFilter {
        limit: 0,
        offset: 0,
        ..filter.clone()
    };

    let total = match po_db::repo::count_pos(&state.db, &count_filter).await {
        Ok(v) => v,
        Err(e) => return json_error(WebError::from(e)),
    };

    match po_db::repo::list_pos(&state.db, &filter).await {
        Ok(rows) => {
            let items: Vec<Value> = rows
                .iter()
                .map(|entry| {
                    let po = &entry.po;
                    json!({
                        "id": po.id,
                        "po_number": po.po_number,
                        "po_date": po.po_date,
                        "supplier_name": entry.supplier_name,
                        "subtotal": po.subtotal,
                        "tax_amount": po.tax_amount,
                        "total_amount": po.total_amount,
                        "currency": po.currency,
                        "status": po.status,
                        // `priority_source` ikut dikirim karena tanpa asal-usul, "urgent"
                        // tidak bisa dibedakan antara terbaca dari dokumen, ditetapkan
                        // operator, atau berasal dari seed — dan itu mengubah arti angka
                        // presisi deteksi di BAB 5.
                        "priority": po.priority,
                        "priority_source": po.priority_source,
                        "updated_at": po.updated_at,
                    })
                })
                .collect();

            Json(json!({
                "total": total,
                "page": page,
                "per_page": per_page,
                "items": items,
            }))
            .into_response()
        }
        Err(e) => json_error(WebError::from(e)),
    }
}

/// `GET /api/pos/:id`
pub async fn get_po(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
) -> Response {
    if sess.is_none() {
        return json_error(WebError::Unauthorized);
    }
    let po_id = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return json_error(e),
    };

    let po = match po_db::repo::get_po(&state.db, po_id).await {
        Ok(Some(po)) => po,
        Ok(None) => return json_error(WebError::NotFound(format!("PO #{po_id}"))),
        Err(e) => return json_error(WebError::from(e)),
    };

    let items = match po_db::repo::items_of(&state.db, po_id).await {
        Ok(v) => v,
        Err(e) => return json_error(WebError::from(e)),
    };

    let supplier_name: Option<String> = match po.supplier_id {
        Some(sid) => sqlx::query_as::<_, (String,)>("SELECT name FROM suppliers WHERE id = ?1")
            .bind(sid)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .map(|r| r.0),
        None => None,
    };

    let job: Option<po_db::models::ExtractionJobRow> = sqlx::query_as(
        "SELECT * FROM extraction_jobs WHERE po_id = ?1 ORDER BY id DESC LIMIT 1",
    )
    .bind(po_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    let mut job_json = Value::Null;
    let mut fields_json = Vec::new();
    if let Some(j) = &job {
        job_json = json!({
            "id": j.id,
            "status": j.status,
            "ocr_engine": j.ocr_engine,
            "llm_provider": j.llm_provider,
            "llm_model": j.llm_model,
            "prompt_version": j.prompt_version,
            "overall_confidence": j.overall_confidence,
            "created_at": j.created_at,
            "error_message": j.error_message,
        });
        if let Ok(fields) = po_db::repo::fields_of_job(&state.db, j.id).await {
            fields_json = fields
                .iter()
                .map(|f| {
                    json!({
                        "field_path": f.field_path,
                        "raw_value": f.raw_value,
                        "normalized_value": f.normalized_value,
                        "confidence": f.confidence,
                        "validation_flags": f.validation_flags,
                    })
                })
                .collect();
        }
    }

    Json(json!({
        "po": {
            "id": po.id,
            "po_number": po.po_number,
            "po_date": po.po_date,
            "supplier_name": supplier_name,
            "buyer_name": po.buyer_name,
            "subtotal": po.subtotal,
            "tax_rate": po.tax_rate,
            "tax_amount": po.tax_amount,
            "shipping": po.shipping,
            "discount": po.discount,
            "total_amount": po.total_amount,
            "currency": po.currency,
            "payment_terms": po.payment_terms,
            "notes": po.notes,
            "status": po.status,
            "priority": po.priority,
            "priority_source": po.priority_source,
            "updated_at": po.updated_at,
        },
        "items": items.iter().map(|i| json!({
            "id": i.id,
            "line_no": i.line_no,
            "description": i.description,
            "qty": i.qty,
            "unit": i.unit,
            "unit_price": i.unit_price,
            "line_total": i.line_total,
        })).collect::<Vec<_>>(),
        "job": job_json,
        "fields": fields_json,
    }))
    .into_response()
}

/// `POST /api/pos/:id/review` — kirim koreksi (butuh hak tulis).
///
/// Body: `{ "fields": { "total_amount": "1250000" }, "items": [{ "id": 4, "qty": "12" }] }`
///
/// Nilai dikirim sebagai **string** agar sama persis dengan yang diketik pengguna di
/// formulir HTML; parsing tetap dilakukan oleh fungsi yang sama (`build_patch`).
pub async fn submit_review(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
    Json(body): Json<Value>,
) -> Response {
    let Some(sess) = sess else {
        return json_error(WebError::Unauthorized);
    };
    if let Err(e) = sess.require_write() {
        return json_error(WebError::from(e));
    }

    let po_id = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return json_error(e),
    };

    let po = match po_db::repo::get_po(&state.db, po_id).await {
        Ok(Some(po)) => po,
        Ok(None) => return json_error(WebError::NotFound(format!("PO #{po_id}"))),
        Err(e) => return json_error(WebError::from(e)),
    };
    let items = match po_db::repo::items_of(&state.db, po_id).await {
        Ok(v) => v,
        Err(e) => return json_error(WebError::from(e)),
    };

    // Ratakan body JSON menjadi bentuk formulir agar logika validasi tidak diduplikasi.
    let mut form: HashMap<String, String> = HashMap::new();
    if let Some(fields) = body.get("fields").and_then(|v| v.as_object()) {
        for (k, v) in fields {
            if let Some(s) = value_as_string(v) {
                form.insert(k.clone(), s);
            }
        }
    }
    if let Some(items_json) = body.get("items").and_then(|v| v.as_array()) {
        for entry in items_json {
            let Some(item_id) = entry.get("id").and_then(|v| v.as_i64()) else {
                continue;
            };
            for col in ["qty", "unit_price", "line_total"] {
                if let Some(s) = entry.get(col).and_then(value_as_string) {
                    form.insert(format!("item_{item_id}_{col}"), s);
                }
            }
        }
    }

    let patch = match super::review::build_patch_for_api(&po, &items, &form) {
        Ok(p) => p,
        Err(e) => return json_error(e),
    };

    match po_db::repo::update_po_from_review(&state.db, po_id, &patch).await {
        Ok(changes) => {
            let job_id = job_id_of(&state, po_id).await;
            let mut audit_ok = true;
            for (field, old, new) in &changes {
                if po_db::repo::insert_audit(
                    &state.db,
                    job_id,
                    Some(po_id),
                    Some(sess.user_id),
                    field,
                    Some(old),
                    Some(new),
                    "corrected",
                )
                .await
                .is_err()
                {
                    audit_ok = false;
                }
            }
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "po_id": po_id,
                    "changes": changes.iter().map(|(f, o, n)| json!({
                        "field": f, "old": o, "new": n
                    })).collect::<Vec<_>>(),
                    "audit_written": audit_ok,
                })),
            )
                .into_response()
        }
        Err(e) => json_error(WebError::from(e)),
    }
}

fn value_as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

async fn job_id_of(state: &AppState, po_id: i64) -> Option<i64> {
    sqlx::query_as::<_, (i64,)>(
        "SELECT id FROM extraction_jobs WHERE po_id = ?1 ORDER BY id DESC LIMIT 1",
    )
    .bind(po_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .map(|r| r.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nilai_json_diubah_ke_string() {
        assert_eq!(value_as_string(&json!("abc")), Some("abc".into()));
        assert_eq!(value_as_string(&json!(1250000)), Some("1250000".into()));
        assert_eq!(value_as_string(&json!(1.5)), Some("1.5".into()));
        assert_eq!(value_as_string(&json!(null)), None);
        assert_eq!(value_as_string(&json!([1, 2])), None);
    }
}
