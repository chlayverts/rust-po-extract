//! Halaman login/logout.
//!
//! Catatan keamanan yang dipakai di sini:
//! - pesan galat **tidak membedakan** "email tidak ada" dan "kata sandi salah";
//! - cookie bersifat `HttpOnly` + `SameSite=Lax`, token dirotasi setiap login;
//! - setelah login, pengguna dikembalikan ke halaman tujuan yang aman (hanya jalur
//!   internal — mencegah *open redirect*).

use std::collections::HashMap;

use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;

use crate::web::auth_mw::{
    clear_cookie, cookie_value, session_cookie, view_of, CurrentUser, COOKIE_NAME,
};
use crate::web::handlers::WebError;
use crate::web::templates::{esc, layout};
use crate::web::AppState;

/// Umur sesi: 8 jam kerja. Cukup untuk satu hari demo, tidak berlarut-larut.
const SESSION_TTL: i64 = 8 * 60 * 60;

pub async fn login_form(
    State(_state): State<AppState>,
    CurrentUser(sess): CurrentUser,
    query: axum::extract::Query<HashMap<String, String>>,
) -> Result<Html<String>, WebError> {
    let view = view_of(sess.as_ref());
    let next = query
        .get("next")
        .filter(|n| is_safe_next(n))
        .cloned()
        .unwrap_or_else(|| "/".to_string());

    let mut body = String::with_capacity(2048);
    body.push_str("<section class=\"card login\">");
    body.push_str("<h1>Masuk</h1>");
    body.push_str("<p class=\"sub\">Gunakan akun yang terdaftar. Peran menentukan hak akses: staf dapat mengoreksi, pimpinan hanya melihat.</p>");

    if let Some(err) = query.get("err") {
        body.push_str(&format!(
            "<div class=\"flash bad\" role=\"alert\">{}</div>",
            esc(err)
        ));
    }

    body.push_str("<form method=\"post\" action=\"/login\" autocomplete=\"on\">");
    body.push_str("<div class=\"field\"><label for=\"email\">Email</label>");
    body.push_str("<input id=\"email\" name=\"email\" type=\"email\" required maxlength=\"120\" autocomplete=\"username\"></div>");
    body.push_str("<div class=\"field\"><label for=\"password\">Kata sandi</label>");
    body.push_str("<input id=\"password\" name=\"password\" type=\"password\" required maxlength=\"200\" autocomplete=\"current-password\"></div>");
    body.push_str(&format!(
        "<input type=\"hidden\" name=\"next\" value=\"{}\">",
        esc(&next)
    ));
    body.push_str("<button class=\"btn primary\" type=\"submit\">Masuk</button>");
    body.push_str("</form>");
    body.push_str("<p class=\"hint\">Akun contoh dari <code>db/seed.sql</code>: <code>admin@pengadaan.local</code>. Kata sandi contoh harus diganti sebelum sistem dipakai sungguhan.</p>");
    body.push_str("</section>");

    Ok(Html(layout("Masuk", view.as_ref(), "", &body)))
}

pub async fn login_submit(
    State(state): State<AppState>,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Response, WebError> {
    let email = form.get("email").map(|s| s.trim().to_string()).unwrap_or_default();
    let password = form.get("password").cloned().unwrap_or_default();
    // Log tanpa nilai rahasia: hanya panjang & panjang email. Tanpa jejak ini, kegagalan
    // login di CI tidak dapat dibedakan antara "formulir tidak terurai" dan "sandi salah".
    tracing::debug!(
        email_panjang = email.chars().count(),
        sandi_panjang = password.chars().count(),
        ada_email = !email.is_empty(),
        ada_sandi = !password.is_empty(),
        "formulir login diterima"
    );
    let next = match form.get("next") {
        Some(n) if is_safe_next(n) => n.clone(),
        _ => "/".to_string(),
    };

    if email.is_empty() || password.is_empty() {
        return Ok(Redirect::to(&format!(
            "/login?err={}",
            urlencode("Email dan kata sandi wajib diisi")
        ))
        .into_response());
    }

    // Pembatasan laju sederhana ada di lapisan reverse proxy pada penyebaran nyata;
    // di sini cukup log untuk memantau percobaan gagal.
    let outcome =
        po_auth::login(&state.db, &email, &password, std::time::Duration::from_secs(SESSION_TTL as u64))
            .await;

    match outcome {
        Ok(ok) => {
            tracing::info!(user_id = ok.user_id, "sesi dibuat");
            let mut resp = Redirect::to(&next).into_response();
            if let Ok(hv) = session_cookie(&ok.token, SESSION_TTL).parse() {
                resp.headers_mut().insert(SET_COOKIE, hv);
            }
            Ok(resp)
        }
        Err(err) => {
            tracing::warn!(%err, "login ditolak");
            // Pesan seragam: tidak membocorkan apakah akun terdaftar.
            Ok(Redirect::to(&format!(
                "/login?err={}&next={}",
                urlencode("Email atau kata sandi tidak cocok"),
                urlencode(&next)
            ))
            .into_response())
        }
    }
}

pub async fn logout(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Response, WebError> {
    let token = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| cookie_value(Some(h), COOKIE_NAME));

    if let Some(token) = token {
        let _ = po_auth::logout(&state.db, &token).await;
    }

    let mut resp = Redirect::to("/login").into_response();
    if let Ok(hv) = clear_cookie().parse() {
        resp.headers_mut().insert(SET_COOKIE, hv);
    }
    Ok(resp)
}

/// Hanya izinkan jalur internal (`/...`), bukan URL absolut.
///
/// Tanpa pemeriksaan ini, `/login?next=//situs-jahat.example` akan mengalihkan pengguna
/// ke domain lain setelah login (open redirect) — pola phishing klasik.
pub fn is_safe_next(next: &str) -> bool {
    let n = next.trim();
    n.starts_with('/')
        && !n.starts_with("//")
        && !n.contains("\\")
        && !n.contains('\n')
        && !n.contains('\r')
        && n.len() <= 200
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_internal_diizinkan() {
        assert!(is_safe_next("/"));
        assert!(is_safe_next("/po"));
        assert!(is_safe_next("/po/12/review"));
    }

    #[test]
    fn open_redirect_ditolak() {
        assert!(!is_safe_next("//situs-jahat.example"));
        assert!(!is_safe_next("https://situs-jahat.example"));
        assert!(!is_safe_next("http://x"));
        assert!(!is_safe_next("/\\situs-jahat.example"));
        assert!(!is_safe_next("javascript:alert(1)"));
        assert!(!is_safe_next("/ok\nLocation: http://jahat"));
        assert!(!is_safe_next(""));
    }

    #[test]
    fn next_terlalu_panjang_ditolak() {
        let panjang = format!("/{}", "a".repeat(300));
        assert!(!is_safe_next(&panjang));
    }

    #[test]
    fn urlencode_pesan_galat_aman() {
        let e = urlencode("Email atau kata sandi tidak cocok");
        assert!(!e.contains(' '));
        assert!(e.contains("%20"));
    }
}
