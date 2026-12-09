//! Middleware sesi: membaca cookie, memvalidasi token, menyuntikkan `Session` ke request.
//!
//! Alurnya sengaja "lembut" (soft): request **tidak** ditolak di sini, tetapi sesi
//! (bila ada) ditempel ke `extensions`. Setiap handler kemudian memutuskan sendiri
//! apakah butuh login (`require_login`) atau butuh hak tulis (`require_write`).
//!
//! Keuntungannya: halaman publik (dasbor ringkas, login) tetap dapat diakses, sementara
//! halaman yang butuh identitas memakai satu jalur pemeriksaan yang sama.

use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;

use super::AppState;
use crate::web::templates::SessionView;
use po_auth::{verify_session, Session};

/// Nama cookie sesi. `HttpOnly` + `SameSite=Lax` diatur saat penulisan cookie.
pub const COOKIE_NAME: &str = "po_session";

/// Ambil nilai cookie dari header `Cookie`.
pub fn cookie_value(header: Option<&str>, name: &str) -> Option<String> {
    let header = header?;
    for part in header.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            if key.trim() == name {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Middleware: validasi sesi lalu simpan di extension.
pub async fn load_session(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| cookie_value(Some(h), COOKIE_NAME));

    if let Some(token) = token {
        match verify_session(&state.db, &token).await {
            Ok(session) => {
                req.extensions_mut().insert(session);
            }
            Err(err) => {
                // Jangan log token — cukup alasannya.
                tracing::debug!(alasan = %err, "sesi ditolak");
            }
        }
    }

    next.run(req).await
}

/// Ekstraktor sesi opsional untuk handler.
///
/// Ditulis sendiri (bukan `Option<Extension<Session>>`) agar perilakunya eksplisit dan
/// tidak bergantung pada varian API ekstraktor opsional: bila middleware tidak menemukan
/// sesi valid, `CurrentUser(None)` — tidak pernah menolak request. Handler yang menentukan
/// sendiri apakah login diperlukan.
pub struct CurrentUser(pub Option<Session>);

#[async_trait::async_trait]
impl<S> FromRequestParts<S> for CurrentUser
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(CurrentUser(parts.extensions.get::<Session>().cloned()))
    }
}

/// Ambil sesi dari extension (bila sudah login).
pub fn session_of(req: &Request) -> Option<Session> {
    req.extensions().get::<Session>().cloned()
}

/// Bentuk ringkas untuk template.
pub fn view_of(session: Option<&Session>) -> Option<SessionView> {
    session.map(|s| SessionView {
        name: s.name.clone(),
        role_label: s.role.label().to_string(),
        can_write: s.role.can_write(),
        is_admin: s.role.is_admin(),
    })
}

/// Bangun header `Set-Cookie` untuk sesi baru.
///
/// `Secure` sengaja **tidak** dipasang: aplikasi ini dirancang jalan di `localhost`
/// (HTTP) untuk demo skripsi. Untuk penyebaran nyata, aktifkan `Secure` dan HTTPS —
/// catatan ini masuk BAB 6 (keterbatasan).
pub fn session_cookie(token: &str, max_age_secs: i64) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{}",
        secure_flag()
    )
}

/// Cookie yang menghapus sesi di browser.
pub fn clear_cookie() -> String {
    format!(
        "{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        secure_flag()
    )
}

/// Tambahan `; Secure` bila penyebaran berjalan di HTTPS.
///
/// Di lingkungan pengembangan (HTTP biasa), `Secure` membuat peramban **membuang** cookie
/// sesi sehingga login tampak berhasil lalu langsung logout — karena itu penandanya
/// eksplisit, bukan otomatis. Di penyebaran nyata, setel `COOKIE_SECURE=1`; tanpa itu
/// cookie sesi ikut terkirim pada permintaan HTTP polos dan dapat disadap di jaringan
/// bersama.
pub fn secure_flag() -> &'static str {
    if secure_aktif() {
        "; Secure"
    } else {
        ""
    }
}

/// Apakah `COOKIE_SECURE` aktif. Dipakai `secure_flag()` **dan** peringatan saat `serve`
/// start, supaya keduanya tidak pernah berbeda tafsir soal nilai environment yang sama.
pub fn secure_aktif() -> bool {
    matches!(
        std::env::var("COOKIE_SECURE"),
        Ok(v) if v == "1" || v.eq_ignore_ascii_case("true")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_ditemukan_di_tengah_header() {
        let header = "a=1; po_session=abc123; b=2";
        assert_eq!(
            cookie_value(Some(header), COOKIE_NAME),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn cookie_tidak_ada_mengembalikan_none() {
        assert_eq!(cookie_value(Some("a=1; b=2"), COOKIE_NAME), None);
        assert_eq!(cookie_value(None, COOKIE_NAME), None);
        assert_eq!(cookie_value(Some(""), COOKIE_NAME), None);
    }

    #[test]
    fn cookie_nama_serupa_tidak_tertukar() {
        // `po_session_lama` bukan `po_session`
        assert_eq!(cookie_value(Some("po_session_lama=x"), COOKIE_NAME), None);
    }

    #[test]
    fn cookie_dengan_spasi_dirapikan() {
        assert_eq!(
            cookie_value(Some("  po_session = nilai  "), COOKIE_NAME),
            Some("nilai".to_string())
        );
    }

    #[test]
    fn set_cookie_memuat_atribut_keamanan() {
        let c = session_cookie("tok", 3600);
        assert!(c.contains("HttpOnly"), "cookie harus HttpOnly");
        assert!(c.contains("SameSite=Lax"), "cookie harus SameSite");
        assert!(c.contains("Max-Age=3600"));
        assert!(c.contains("Path=/"));
    }

    #[test]
    fn clear_cookie_langsung_kedaluwarsa() {
        assert!(clear_cookie().contains("Max-Age=0"));
    }
}
