//! Handler per halaman. Setiap modul kecil dan berdiri sendiri agar mudah diuji
//! dan mudah ditunjuk saat sidang ("fungsi inilah yang merender halaman review").

pub mod api;
pub mod auth;
pub mod dashboard;
pub mod document;
pub mod health;
pub mod po_detail;
pub mod po_list;
pub mod review;
pub mod upload;

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};

use crate::web::templates::error_page;
use crate::web::AppState;

/// Isi status layanan — **satu** sumber untuk `/healthz` dan `/api/health`.
///
/// Sebelumnya kedua handler menyalin blok JSON yang sama, sehingga satu perbaikan bisa
/// tertinggal di salah satunya (mis. menambah informasi versi). Uji e2e membandingkan
/// kedua jawaban agar tidak bisa menyimpang lagi.
pub async fn status_layanan(state: &AppState) -> serde_json::Value {
    // Query ringan: health check tidak boleh bisa menggantung.
    let db_ok = sqlx::query_as::<_, (i64,)>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    serde_json::json!({
        "status": if db_ok { "ok" } else { "degraded" },
        "database": db_ok,
        "ocr_engine": state.ocr_engine,
        "llm_model": state.llm_model,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

/// Galat yang bisa muncul di handler web.
#[derive(Debug)]
pub enum WebError {
    /// Belum login → arahkan ke /login.
    Unauthorized,
    /// Sudah login tetapi perannya tidak cukup.
    Forbidden,
    /// Permintaan sah bentuknya tetapi **tidak boleh** dilakukan pada data ini
    /// (mis. menyetujui PO yang sudah ditolak). Dibedakan dari `BadRequest` karena
    /// pengguna tidak salah mengetik apa pun — ia hanya menekan tombol yang sudah
    /// tidak berlaku.
    Conflict(String),
    /// Data tidak ditemukan.
    NotFound(String),
    /// Masukan pengguna tidak valid (pesan aman untuk ditampilkan).
    BadRequest(String),
    /// Terlalu banyak permintaan dalam waktu singkat (pembatas login).
    TooManyRequests(String),
    /// Masalah database/IO.
    Internal(String),
}

impl WebError {
    pub fn status(&self) -> StatusCode {
        match self {
            WebError::Unauthorized => StatusCode::UNAUTHORIZED,
            WebError::Forbidden => StatusCode::FORBIDDEN,
            WebError::Conflict(_) => StatusCode::CONFLICT,
            WebError::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            WebError::NotFound(_) => StatusCode::NOT_FOUND,
            WebError::BadRequest(_) => StatusCode::BAD_REQUEST,
            WebError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            WebError::Unauthorized => "Perlu masuk",
            WebError::Forbidden => "Tidak punya izin",
            WebError::Conflict(_) => "Tidak dapat dilakukan",
            WebError::TooManyRequests(_) => "Terlalu banyak percobaan",
            WebError::NotFound(_) => "Tidak ditemukan",
            WebError::BadRequest(_) => "Masukan tidak valid",
            WebError::Internal(_) => "Terjadi kesalahan",
        }
    }

    /// Pesan yang aman ditampilkan ke pengguna.
    ///
    /// Galat internal **tidak** menampilkan detail teknis (jalur berkas, potongan SQL)
    /// ke halaman; detailnya hanya masuk log. Ini praktik keamanan standar sekaligus
    /// menjaga tampilan tetap bisa dipakai saat demo.
    pub fn public_detail(&self) -> String {
        match self {
            WebError::Unauthorized => "Silakan masuk lebih dulu untuk membuka halaman ini.".into(),
            WebError::Forbidden => "Peran Anda hanya dapat melihat data, tidak mengubahnya.".into(),
            WebError::Conflict(msg) => msg.clone(),
            WebError::TooManyRequests(msg) => msg.clone(),
            WebError::NotFound(what) => format!("{what} tidak ditemukan."),
            WebError::BadRequest(msg) => msg.clone(),
            WebError::Internal(_) => {
                "Permintaan tidak dapat diproses. Periksa log server untuk rincian.".into()
            }
        }
    }
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebError::Internal(msg) => write!(f, "internal: {msg}"),
            other => write!(f, "{}", other.public_detail()),
        }
    }
}

impl From<po_db::DbError> for WebError {
    fn from(e: po_db::DbError) -> Self {
        match e {
            po_db::DbError::NotFound(what) => WebError::NotFound(what),
            // Pelanggaran aturan data **bukan** kegagalan server: pengguna mengirim nilai
            // yang ditolak basis data (mis. `po_number` yang sudah dipakai PO lain).
            // Dulu semuanya menjadi 500 "Terjadi kesalahan", sehingga operator tidak tahu
            // bahwa masalahnya ada di nilai yang ia ketik dan mencoba berulang kali.
            po_db::DbError::Constraint(msg) => {
                tracing::info!(error = %msg, "permintaan ditolak aturan data");
                WebError::Conflict(format!("Data tidak dapat disimpan: {msg}"))
            }
            other => {
                tracing::error!(error = %other, "kesalahan database di handler web");
                WebError::Internal(other.to_string())
            }
        }
    }
}

impl From<po_auth::AuthError> for WebError {
    fn from(e: po_auth::AuthError) -> Self {
        match e {
            po_auth::AuthError::InvalidCredentials | po_auth::AuthError::SessionExpired => {
                WebError::Unauthorized
            }
            po_auth::AuthError::Forbidden => WebError::Forbidden,
            other => {
                tracing::error!(error = %other, "kesalahan autentikasi");
                WebError::Internal(other.to_string())
            }
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        // Belum login → redirect ke /login?next=... tidak bisa dilakukan di sini karena
        // kita tidak menyimpan URI asal; halaman login tetap memberi jalan kembali.
        if matches!(self, WebError::Unauthorized) {
            return Redirect::to("/login").into_response();
        }
        // Halaman galat tidak menampilkan identitas: cukup judul, sebab, dan jalan kembali.
        let body = error_page(
            self.status().as_u16(),
            self.title(),
            &self.public_detail(),
            None,
        );
        (self.status(), Html(body)).into_response()
    }
}

/// Ambil id numerik dari path; selain itu `BadRequest`.
pub fn parse_id(raw: &str) -> Result<i64, WebError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| WebError::BadRequest("identitas harus berupa angka positif".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_id_menerima_angka_positif() {
        assert_eq!(parse_id("12").unwrap(), 12);
        assert_eq!(parse_id(" 7 ").unwrap(), 7);
    }

    #[test]
    fn parse_id_menolak_nol_negatif_dan_teks() {
        assert!(parse_id("0").is_err());
        assert!(parse_id("-3").is_err());
        assert!(parse_id("abc").is_err());
        assert!(parse_id("").is_err());
        assert!(parse_id("1;DROP TABLE purchase_orders").is_err());
    }

    #[test]
    fn status_galat_sesuai_jenis() {
        assert_eq!(WebError::Unauthorized.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(WebError::Forbidden.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            WebError::NotFound("PO".into()).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            WebError::BadRequest("x".into()).status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            WebError::Internal("x".into()).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn detail_internal_tidak_membocorkan_pesan_asli() {
        let e = WebError::Internal("gagal buka /home/user/rahasia.db: permission denied".into());
        let shown = e.public_detail();
        assert!(!shown.contains("/home/user"));
        assert!(!shown.contains("permission"));
        assert!(shown.contains("log server"));
    }

    #[test]
    fn detail_bad_request_ditampilkan_apa_adanya() {
        let e = WebError::BadRequest("Jumlah harus lebih dari nol".into());
        assert_eq!(e.public_detail(), "Jumlah harus lebih dari nol");
    }
}
