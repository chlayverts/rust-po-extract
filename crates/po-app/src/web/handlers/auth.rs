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

/// Pembatas percobaan login per alamat IP.
///
/// Sebelumnya tidak ada sama sekali: kata sandi sepanjang apa pun dapat ditebak tanpa
/// batas lewat formulir. Catatan "pembatasan ada di reverse proxy" berlaku untuk
/// penyebaran tertentu saja — build ini harus aman apa adanya.
///
/// Pilihannya sengaja sederhana: **jendela geser** 15 menit dengan maksimum 10 kegagalan.
/// Bukan penghitung per akun (itu akan membocorkan akun mana yang ada), dan bukan token
/// bucket (tidak perlu presisi untuk tujuan ini). Login berhasil menghapus catatan IP
/// tersebut, supaya pengguna sah yang sempat salah ketik tidak terkunci seharian.
///
/// Batas ini disimpan di memori proses. Untuk satu proses (cara `po-app serve` berjalan)
/// itu cukup; bila nanti dijalankan banyak replika, pembatasnya harus pindah ke Redis.
pub struct LoginLimiter {
    jendela: std::time::Duration,
    maks: usize,
    catatan: std::sync::Mutex<std::collections::HashMap<String, Vec<std::time::Instant>>>,
    /// Jumlah penyisipan sejak penyapuan terakhir.
    ///
    /// Penyapuan **tidak** dijalankan setiap kali peta melewati ambang: dengan peta yang penuh
    /// entri yang masih hidup, pemeriksaan `len() > ambang` bernilai benar terus-menerus dan
    /// seluruh peta dipindai pada **setiap** percobaan login — biaya O(n) per permintaan yang
    /// justru bisa dipicu penyerang. Menyapu sekali per `SAPU_SETIAP` sisipan membuat biayanya
    /// teramortisasi, berapa pun besar petanya.
    sisip_sejak_sapu: std::sync::atomic::AtomicUsize,
}

/// Batas jumlah kunci yang disimpan.
///
/// Kuncinya adalah `ip|email`: keduanya datang dari permintaan, jadi jumlah kunci sepenuhnya
/// ditentukan penyerang. Tanpa batas, peta bisa tumbuh sampai kehabisan memori hanya dengan
/// mengirim banyak email berbeda — dan karena kunci disimpan 15 menit, pertumbuhannya tidak
/// melambat sendiri.
const MAKS_KUNCI: usize = 8_192;

/// Penyapuan dilakukan sekali per sekian sisipan (lihat `sisip_sejak_sapu`).
const SAPU_SETIAP: usize = 512;

/// Panjang maksimum email yang masuk kunci pembatas.
///
/// Formulir memasang `maxlength="120"`, tetapi itu hanya berlaku di peramban; permintaan HTTP
/// bisa membawa email sepanjang apa pun. Tanpa pemotongan di sisi server, satu permintaan
/// dengan email 100 KB meninggalkan kunci 100 KB di memori selama 15 menit — dan 8.192 kunci
/// seperti itu berarti ratusan megabita. Email sepanjang ini tidak pernah cocok dengan akun
/// mana pun, jadi memotongnya tidak mengubah keputusan autentikasi.
const MAKS_EMAIL_DI_KUNCI: usize = 120;

impl Default for LoginLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl LoginLimiter {
    pub fn new() -> Self {
        Self::dengan_batas(std::time::Duration::from_secs(15 * 60), 10)
    }

    pub fn dengan_batas(jendela: std::time::Duration, maks: usize) -> Self {
        LoginLimiter {
            jendela,
            maks,
            catatan: std::sync::Mutex::new(std::collections::HashMap::new()),
            sisip_sejak_sapu: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Jumlah kunci yang sedang disimpan.
    ///
    /// Dipakai uji untuk membuktikan petanya terbatas, dan nanti oleh `/metrics` (metrik
    /// sebesar ini yang tidak diukur akan menjadi kebocoran memori yang tidak terlihat).
    pub fn jumlah_kunci(&self) -> usize {
        // `map_or`, bukan `map(..).unwrap_or(..)`: clippy menandai bentuk terakhir dan CI
        // menjalankan clippy dengan `-D warnings`.
        self.catatan.lock().map_or(0, |p| p.len())
    }

    /// Catat satu kegagalan. Mengembalikan `true` bila IP ini sudah melewati batas.
    pub fn catat_gagal(&self, ip: &str) -> bool {
        self.catat_gagal_pada(ip, std::time::Instant::now())
    }

    /// Varian yang dapat diuji tanpa menunggu 15 menit.
    fn catat_gagal_pada(&self, ip: &str, sekarang: std::time::Instant) -> bool {
        // Mutex beracun (panic di thread lain) tidak boleh membuat login mustahil:
        // lebih baik membuka pembatas daripada mengunci semua orang.
        let Ok(mut peta) = self.catatan.lock() else {
            return false;
        };
        // Penyapuan teramortisasi + batas keras. Lihat `sisip_sejak_sapu`: memeriksa
        // `len() > ambang` setiap panggilan akan memindai seluruh peta terus-menerus begitu
        // isinya penuh entri yang masih hidup — tepat keadaan yang bisa dipicu penyerang.
        let ke = self
            .sisip_sejak_sapu
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // `is_multiple_of()` baru stabil di Rust 1.87, sedangkan repo ini menjanjikan
        // stable ≥ 1.80 (docs/07). Sisa bagi sudah jelas di sini; allow-nya disertai alasan,
        // bukan dibiarkan sebagai peringatan yang tak dibaca.
        #[allow(clippy::manual_is_multiple_of)]
        let giliran_sapu = ke % SAPU_SETIAP == 0;
        if giliran_sapu || peta.len() > MAKS_KUNCI {
            sapu(&mut peta, sekarang, self.jendela);
        }
        let v = peta.entry(ip.to_string()).or_default();
        v.retain(|t| sekarang.duration_since(*t) < self.jendela);
        v.push(sekarang);
        v.len() > self.maks
    }

    /// Banyaknya kegagalan tercatat untuk satu kunci (untuk uji penyapuan).
    #[cfg(test)]
    fn jumlah_gagal(&self, kunci: &str) -> usize {
        self.catatan
            .lock()
            .map_or(0, |p| p.get(kunci).map_or(0, |v| v.len()))
    }

    /// Apakah IP ini sedang diblokir (tanpa menambah hitungan).
    pub fn diblokir(&self, ip: &str) -> bool {
        let Ok(peta) = self.catatan.lock() else {
            return false;
        };
        let Some(v) = peta.get(ip) else {
            return false;
        };
        let sekarang = std::time::Instant::now();
        v.iter()
            .filter(|t| sekarang.duration_since(**t) < self.jendela)
            .count()
            > self.maks
    }

    /// Login berhasil → lupakan kegagalan IP ini.
    pub fn lupakan(&self, ip: &str) {
        if let Ok(mut peta) = self.catatan.lock() {
            peta.remove(ip);
        }
    }
}

/// Buang catatan kedaluwarsa; bila masih terlalu banyak, buang yang paling lama.
///
/// Dua tahap, bukan satu: tahap pertama yang murah (kedaluwarsa) menyelesaikan hampir semua
/// keadaan nyata. Tahap kedua hanya berjalan bila penyerang memang menahan ribuan kunci
/// **hidup** sekaligus — dan di situ pilihannya cuma membuang yang paling lama atau membiarkan
/// memori tumbuh tanpa batas. Yang dibuang adalah kegagalan terlama, jadi blokir terbaru (yang
/// paling relevan untuk keamanan) bertahan.
fn sapu(
    peta: &mut std::collections::HashMap<String, Vec<std::time::Instant>>,
    sekarang: std::time::Instant,
    jendela: std::time::Duration,
) {
    peta.retain(|_, v| {
        v.retain(|t| sekarang.duration_since(*t) < jendela);
        !v.is_empty()
    });
    if peta.len() <= MAKS_KUNCI {
        return;
    }
    let mut umur: Vec<(std::time::Instant, &str)> = peta
        .iter()
        .filter_map(|(k, v)| v.last().map(|t| (*t, k.as_str())))
        .collect();
    umur.sort_unstable_by_key(|(t, _)| *t);
    let buang: Vec<String> = umur
        .into_iter()
        .take(peta.len() - MAKS_KUNCI)
        .map(|(_, k)| k.to_string())
        .collect();
    for k in buang {
        peta.remove(&k);
    }
}

/// Alamat IP klien untuk pembatas login.
///
/// `ConnectInfo` hanya tersedia bila server dijalankan lewat `into_make_service_with_connect_info`.
/// Bila tidak ada, dipakai penanda tetap `"lokal"` — pembatas tetap berlaku, hanya saja
/// berlaku untuk semua klien sekaligus. Itu pilihan yang sadar: lebih baik terlalu ketat
/// daripada tanpa batas sama sekali.
///
/// **`X-Forwarded-For`** hanya dibaca bila `TRUST_PROXY=1` (pemasangan di belakang
/// Caddy/Nginx sendiri, docs/14). Tanpa itu, semua permintaan dari proxy tampak berasal
/// dari `127.0.0.1`, sehingga **satu** penyerang yang menghabiskan jatah percobaan
/// mengunci seluruh pengguna di kantor itu — dan sebaliknya, catatan per IP menjadi
/// tidak berarti. Nilai yang diambil adalah entri **paling kanan**: entri itu ditulis
/// oleh proxy kita sendiri (entri di kirinya bisa dikarang klien), jadi memakai entri
/// kiri berarti membiarkan penyerang memilih kunci pembatasnya sendiri.
///
/// Saat proxy tidak dipercaya, header diabaikan sepenuhnya — persis seperti sebelumnya.
pub fn alamat_klien(
    cx: &Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    trust_proxy: bool,
    xff: Option<&str>,
) -> String {
    if trust_proxy {
        if let Some(ip) = xff.and_then(entri_xff_terakhir) {
            return ip;
        }
    }
    match cx {
        Some(axum::extract::ConnectInfo(addr)) => addr.ip().to_string(),
        None => "lokal".to_string(),
    }
}

/// Entri `X-Forwarded-For` paling kanan yang berbentuk alamat IP wajar.
fn entri_xff_terakhir(xff: &str) -> Option<String> {
    let kandidat = xff.split(',').map(str::trim).rfind(|s| !s.is_empty())?;
    // Bentuk `ip[:port]` (IPv4) atau `[v6]:port`; ambil bagian IP-nya saja.
    let ip = if let Some(rest) = kandidat.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        kandidat
            .rsplit_once(':')
            .map(|(h, p)| {
                if p.chars().all(|c| c.is_ascii_digit()) {
                    h
                } else {
                    kandidat
                }
            })
            .unwrap_or(kandidat)
    };
    let ip = ip.trim();
    if ip.is_empty()
        || ip.len() > 64
        || !ip
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':')
    {
        return None;
    }
    Some(ip.to_string())
}

/// Kunci pembatas login: satu pasangan (IP, akun).
///
/// Bukan IP saja: di belakang satu proxy/NAT, IP saja berarti satu penyerang dapat
/// mengunci semua orang. Bukan akun saja: itu membocorkan akun mana yang ada (jawaban
/// berbeda antar-akun) dan membuka *lockout* yang ditargetkan. Pasangan keduanya tetap
/// membatasi tebakan per akun tanpa memblokir rekan satu kantor.
pub fn kunci_pembatas(ip: &str, email: &str) -> String {
    // Panjang dibatasi di sini, bukan hanya di formulir: `maxlength` hanya berlaku di
    // peramban, sedangkan kunci ini disimpan di memori selama jendela berlaku.
    let email: String = email
        .trim()
        .to_ascii_lowercase()
        .chars()
        .take(MAKS_EMAIL_DI_KUNCI)
        .collect();
    let ip: String = ip.chars().take(64).collect();
    format!("{ip}|{email}")
}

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

    if let Some(pesan) = query.get("err").and_then(|kode| pesan_galat(kode)) {
        body.push_str(&format!(
            "<div class=\"flash bad\" role=\"alert\">{}</div>",
            esc(pesan)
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
    // Petunjuk ini sebelumnya menyebut `admin@pengadaan.local` seolah berasal dari
    // `db/seed.sql`, padahal berkas itu berisi `admin@example.com` dengan hash placeholder.
    // Akibatnya nyata: operator mengira cukup "mengganti sandi contoh", padahal akunnya
    // memang tidak pernah ada — dan satu-satunya akun yang bisa masuk adalah yang dibuat
    // lewat `create-user`.
    body.push_str(
        "<p class=\"hint\">Belum punya akun? Akun contoh di <code>db/seed.sql</code> \
         (<code>admin@example.com</code>) memakai kata sandi placeholder dan \
         <strong>tidak dapat dipakai masuk</strong>. Buat akun nyata dengan \
         <code>po-app create-user --email anda@contoh.id --name \"Nama\" --role admin</code> \
         (di Docker: <code>docker compose exec app po-app create-user ...</code>).</p>",
    );
    body.push_str("</section>");

    Ok(Html(layout("Masuk", view.as_ref(), "", &body)))
}

pub async fn login_submit(
    State(state): State<AppState>,
    cx: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Response, WebError> {
    let xff = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let ip = alamat_klien(&cx, state.trust_proxy, xff);
    let email = form
        .get("email")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let kunci = kunci_pembatas(&ip, &email);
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
        return Ok(Redirect::to("/login?err=kosong").into_response());
    }

    // Blokir **sebelum** memeriksa kata sandi. Kalau pemeriksaan dilakukan lebih dulu,
    // kata sandi yang kebetulan benar tetap diterima meski IP-nya sudah diblokir — artinya
    // pembatas hanya memperlambat tebakan yang salah, bukan menghentikan percobaan.
    let diblokir =
        state.login_limiter.diblokir(&kunci).await || state.login_limiter_ip.diblokir(&ip).await;
    if diblokir {
        state.metrik.catat_login_diblokir();
        tracing::warn!(ip = %ip, "login dari IP/akun yang diblokir ditolak");
        return Err(WebError::TooManyRequests(
            "Terlalu banyak percobaan masuk. Coba lagi dalam 15 menit.".into(),
        ));
    }

    let outcome = po_auth::login(
        &state.db,
        &email,
        &password,
        std::time::Duration::from_secs(SESSION_TTL as u64),
    )
    .await;

    match outcome {
        Ok(ok) => {
            state.login_limiter.lupakan(&kunci).await;
            state.login_limiter_ip.lupakan(&ip).await;
            tracing::info!(user_id = ok.user_id, "sesi dibuat");
            let mut resp = Redirect::to(&next).into_response();
            if let Ok(hv) = session_cookie(&ok.token, SESSION_TTL).parse() {
                resp.headers_mut().insert(SET_COOKIE, hv);
            }
            Ok(resp)
        }
        Err(err) => {
            let terbatas = state.login_limiter.catat_gagal(&kunci).await;
            // Agregat per IP: penyemprotan ke banyak akun dari satu alamat tetap berhenti.
            let terbatas_ip = state.login_limiter_ip.catat_gagal(&ip).await;
            let terbatas = terbatas || terbatas_ip;
            tracing::warn!(%err, terbatas, "login ditolak");
            // Pesan seragam: tidak membocorkan apakah akun terdaftar. Setelah batas
            // tercapai, jawabannya **429** — bukan sekadar pesan yang sama — supaya
            // penyerang tidak bisa membedakan "salah" dari "diblokir" hanya dari isi
            // halaman, dan supaya percobaan berikutnya benar-benar berhenti.
            if terbatas {
                state.metrik.catat_login_diblokir();
                return Err(WebError::TooManyRequests(format!(
                    "Terlalu banyak percobaan masuk. Coba lagi dalam {} menit.",
                    15
                )));
            }
            Ok(
                Redirect::to(&format!("/login?err=kredensial&next={}", urlencode(&next)))
                    .into_response(),
            )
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
    // `is_control()` menutup seluruh kelas karakter, bukan hanya yang sempat terpikirkan.
    // Sebelumnya TAB lolos: `/%09/evil.example` dibaca peramban sebagai `//evil.example`
    // — *open redirect* ke situs lain sesudah pengguna login. Karakter kontrol lain
    // (NUL, VT) juga tidak pernah sah di dalam jalur; menolaknya lebih murah daripada
    // menebak pembaca URL mana yang mengabaikannya.
    n.starts_with('/')
        && !n.starts_with("//")
        && !n.contains("\\")
        && !n.chars().any(|c: char| c.is_control())
        && n.len() <= 200
}

/// Kode pesan galat yang dikenali di halaman login.
///
/// Halaman login adalah satu-satunya halaman yang dapat dibuka siapa pun, dan teks
/// `?err=` berasal dari URL. Dulu nilainya dirender apa adanya (hanya di-`esc`), sehingga
/// siapa pun dapat mengirim tautan `…/login?err=<kalimat meyakinkan>` yang tampil sebagai
/// pesan resmi sistem — bahan phishing yang sempurna. Sekarang alamat memuat **kode**,
/// dan kode itu dipetakan ke kalimat tetap milik aplikasi. Kode asing → tidak ada pesan,
/// bukan pesan kosong yang membingungkan.
fn pesan_galat(kode: &str) -> Option<&'static str> {
    match kode {
        // `kredensial` sengaja tidak membedakan "email tidak terdaftar" dan "sandi salah".
        "kredensial" => Some("Email atau kata sandi tidak cocok"),
        "kosong" => Some("Email dan kata sandi wajib diisi"),
        "sesi" => Some("Sesi berakhir. Silakan masuk lagi."),
        "keluar" => Some("Anda telah keluar."),
        _ => None,
    }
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

    /// TAB lolos dari pemeriksaan lama (hanya `\\n`/`\\r` yang ditolak), sehingga
    /// `/%09/evil.example` menjadi `//evil.example` di mata peramban: *open redirect*
    /// tepat setelah pengguna memasukkan kata sandi — momen paling meyakinkan untuk
    /// menjebak. Uji ini mengunci seluruh kelas karakter kontrol, bukan satu contoh.
    #[test]
    fn karakter_kontrol_dalam_next_ditolak() {
        assert!(
            !is_safe_next("/\t/evil.example"),
            "TAB lolos → open redirect"
        );
        assert!(!is_safe_next("/\u{0b}/evil.example"), "VT");
        assert!(!is_safe_next("/\u{0}/evil.example"), "NUL");
        assert!(!is_safe_next(" /\u{1f}/x"));
        // Jalur normal dengan spasi tetap boleh: spasi bukan karakter kontrol.
        assert!(is_safe_next("/po?q=po%20list"));
    }

    #[test]
    fn pesan_galat_hanya_dari_whitelist() {
        // Kode yang dikenal → kalimat milik aplikasi.
        assert_eq!(
            pesan_galat("kredensial"),
            Some("Email atau kata sandi tidak cocok")
        );
        assert_eq!(
            pesan_galat("kosong"),
            Some("Email dan kata sandi wajib diisi")
        );
        // Kalimat bebas (percobaan phishing) tidak pernah dirender.
        assert_eq!(pesan_galat("Akun Anda diblokir, hubungi 0812-xxxx"), None);
        assert_eq!(pesan_galat("<script>alert(1)</script>"), None);
    }

    #[test]
    fn next_terlalu_panjang_ditolak() {
        let panjang = format!("/{}", "a".repeat(300));
        assert!(!is_safe_next(&panjang));
    }

    /// Pembatas harus benar-benar mengunci setelah batas tercapai, dan **tidak** mengunci
    /// pengguna sah yang berhasil masuk di tengah jalan.
    #[test]
    fn pembatas_login_mengunci_setelah_batas() {
        use std::time::{Duration, Instant};
        let l = LoginLimiter::dengan_batas(Duration::from_secs(60), 3);
        let t0 = Instant::now();

        for i in 0..3 {
            assert!(
                !l.catat_gagal_pada("10.0.0.1", t0 + Duration::from_secs(i)),
                "kegagalan ke-{i} belum boleh mengunci"
            );
        }
        assert!(
            l.catat_gagal_pada("10.0.0.1", t0 + Duration::from_secs(4)),
            "kegagalan ke-4 harus mengunci"
        );
        // IP lain tidak terkena.
        assert!(!l.catat_gagal_pada("10.0.0.2", t0 + Duration::from_secs(5)));

        // Setelah jendela lewat, catatan lama kedaluwarsa.
        assert!(
            !l.catat_gagal_pada("10.0.0.1", t0 + Duration::from_secs(120)),
            "jendela geser harus membebaskan IP setelah lewat"
        );

        // Status blokir dapat ditanyakan tanpa menambah hitungan, dan itulah yang
        // diperiksa sebelum kata sandi diverifikasi.
        let l2 = LoginLimiter::dengan_batas(Duration::from_secs(60), 2);
        assert!(!l2.diblokir("ip"));
        l2.catat_gagal_pada("ip", t0);
        l2.catat_gagal_pada("ip", t0);
        assert!(
            !l2.diblokir("ip"),
            "dua kegagalan dari batas tiga belum memblokir"
        );
        l2.catat_gagal_pada("ip", t0);
        assert!(l2.diblokir("ip"), "melewati batas harus memblokir");
        // Bertanya berulang tidak melepas blokir (dan tidak menambah hitungan).
        assert!(l2.diblokir("ip"), "pemeriksaan berulang tetap memblokir");
        // Bukti bahwa `diblokir` tidak menambah hitungan: IP dengan tepat `maks`
        // kegagalan tetap di bawah batas, berapa kali pun statusnya ditanyakan.
        let l3 = LoginLimiter::dengan_batas(Duration::from_secs(60), 2);
        l3.catat_gagal_pada("c", t0);
        l3.catat_gagal_pada("c", t0);
        assert!(!l3.diblokir("c"), "tepat di batas belum memblokir");
        assert!(!l3.diblokir("c"), "pemeriksaan tidak menambah hitungan");

        // Login berhasil menghapus catatan.
        let _ = l.catat_gagal_pada("10.0.0.3", t0);
        l.lupakan("10.0.0.3");
        assert!(!l.catat_gagal_pada("10.0.0.3", t0 + Duration::from_secs(1)));
    }

    /// Peta pembatas dibatasi keras. Sebelumnya pembersihan hanya berjalan bila `len() >
    /// 4.096`, dan yang dibuang hanya entri **kedaluwarsa** — penyerang yang mengirim ribuan
    /// kunci baru dalam hitungan detik menahan semuanya tetap hidup, sehingga pemindaian
    /// seluruh peta berjalan pada setiap percobaan login dan memorinya tumbuh tanpa batas.
    #[test]
    fn peta_pembatas_tidak_tumbuh_tanpa_batas() {
        use std::time::{Duration, Instant};
        let l = LoginLimiter::dengan_batas(Duration::from_secs(600), 10);
        let t0 = Instant::now();

        // 3× batas: cukup untuk melewati beberapa kali penyapuan.
        for i in 0..(MAKS_KUNCI * 3) {
            l.catat_gagal_pada(&format!("kunci-{i}"), t0);
        }

        // Batas kerasnya `MAKS_KUNCI`; penyapuan berjalan **sebelum** kunci baru disisipkan,
        // jadi satu kunci bisa lewat sesaat sebelum penyapuan berikutnya.
        assert!(
            l.jumlah_kunci() <= MAKS_KUNCI + 1,
            "peta harus berhenti di batas keras, dapat {}",
            l.jumlah_kunci()
        );
    }

    /// Saat peta penuh entri **hidup**, yang dibuang adalah yang paling lama — blokir terbaru
    /// (yang paling relevan untuk keamanan) harus bertahan.
    #[test]
    fn penyapuan_membuang_kunci_terlama_bukan_terbaru() {
        use std::time::{Duration, Instant};
        let l = LoginLimiter::dengan_batas(Duration::from_secs(3_600), 10);
        let t0 = Instant::now();

        // Isi melewati batas; semuanya masih di dalam jendela (jendela 1 jam), jadi tahap
        // "buang yang kedaluwarsa" tidak menolong dan tahap kedua yang harus bekerja.
        // Waktunya dibuat naik satu milidetik per kunci supaya urutan "paling lama" pasti.
        for i in 0..(MAKS_KUNCI + 1_000) {
            l.catat_gagal_pada(&format!("lama-{i}"), t0 + Duration::from_millis(i as u64));
        }
        // Kegagalan terbaru, setelah semua kunci lama itu.
        assert!(!l.catat_gagal_pada("terbaru", t0 + Duration::from_secs(60)));

        assert!(
            l.jumlah_gagal("terbaru") == 1,
            "kegagalan terbaru tidak boleh ikut terbuang"
        );
        assert_eq!(
            l.jumlah_gagal("lama-0"),
            0,
            "kunci paling lama seharusnya dibuang lebih dulu"
        );
    }

    /// Kunci pembatas disimpan di memori; panjangnya tidak boleh ditentukan permintaan.
    /// `maxlength="120"` di formulir hanya berlaku di peramban.
    #[test]
    fn kunci_pembatas_panjangnya_terbatas() {
        let email_panjang = "a".repeat(100_000);
        let kunci = kunci_pembatas("203.0.113.9", &email_panjang);
        assert!(
            kunci.len() <= 64 + 1 + MAKS_EMAIL_DI_KUNCI,
            "kunci {} karakter, seharusnya <= {}",
            kunci.len(),
            64 + 1 + MAKS_EMAIL_DI_KUNCI
        );
        // Email normal tidak terpotong, dan besar-kecil huruf tidak membedakan kunci.
        assert_eq!(
            kunci_pembatas("203.0.113.9", "  Budi@Contoh.ID "),
            "203.0.113.9|budi@contoh.id"
        );
    }

    /// Di belakang Caddy semua permintaan datang dari `127.0.0.1`. Tanpa membaca
    /// `X-Forwarded-For`, satu penyerang mengunci seluruh kantor; dengan membacanya
    /// tanpa syarat, penyerang memilih sendiri kunci pembatasnya.
    #[test]
    fn alamat_klien_hanya_memakai_xff_bila_proxy_dipercaya() {
        // `ConnectInfo` tidak tersedia di uji unit (router tanpa connect-info):
        // yang diuji adalah pemilihan sumber alamat, bukan pembacaan socket.
        let tanpa_peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>> = None;
        assert_eq!(
            alamat_klien(&tanpa_peer, false, Some("203.0.113.9")),
            "lokal"
        );
        assert_eq!(
            alamat_klien(&tanpa_peer, true, Some("203.0.113.9")),
            "203.0.113.9"
        );
        // Entri paling kanan yang dipakai: entri kiri bisa dikarang klien.
        assert_eq!(
            alamat_klien(&tanpa_peer, true, Some("1.2.3.4, 203.0.113.9")),
            "203.0.113.9"
        );
        // Nilai aneh diabaikan, jatuh ke alamat peer.
        assert_eq!(alamat_klien(&tanpa_peer, true, Some("<script>")), "lokal");
        assert_eq!(alamat_klien(&tanpa_peer, true, Some("  ")), "lokal");
        assert_eq!(alamat_klien(&tanpa_peer, true, None), "lokal");
    }

    #[test]
    fn kunci_pembatas_memisahkan_akun_dan_menormalkan_email() {
        assert_ne!(
            kunci_pembatas("127.0.0.1", "a@pengadaan.local"),
            kunci_pembatas("127.0.0.1", "b@pengadaan.local"),
            "akun berbeda tidak boleh berbagi jatah"
        );
        assert_eq!(
            kunci_pembatas("127.0.0.1", " A@Pengadaan.Local "),
            kunci_pembatas("127.0.0.1", "a@pengadaan.local")
        );
    }

    #[test]
    fn cookie_sesi_selalu_httponly_dan_samesite() {
        let c = session_cookie("token-uji", 60);
        assert!(c.contains("HttpOnly"));
        assert!(c.contains("SameSite=Lax"));
        assert!(c.contains("Path=/"));
        assert!(c.contains("Max-Age=60"));
    }

    #[test]
    fn urlencode_pesan_galat_aman() {
        let e = urlencode("Email atau kata sandi tidak cocok");
        assert!(!e.contains(' '));
        assert!(e.contains("%20"));
    }
}
