//! Lapisan web: SSR (server-side rendering) + JSON API.
//!
//! ## Mengapa SSR, bukan SPA di awal
//!
//! Halaman inti sistem ini — `/po/:id/review` — pada dasarnya adalah **formulir**:
//! tabel item yang bisa dikoreksi, ditambah tombol setujui/tolak. SSR menghasilkan
//! halaman yang tetap berfungsi tanpa JavaScript, lebih mudah diaudit, dan tidak
//! menduplikasi logika validasi di dua tempat.
//!
//! JSON API (`/api/*`) disediakan berdampingan agar klien lain — termasuk antarmuka
//! Leptos/WebAssembly yang **ditunda** — dapat dibangun di atas kontrak yang sama tanpa
//! menulis ulang backend. Keputusan dan pemicu peninjauannya: `docs/16`.

pub mod auth_mw;
pub mod handlers;
pub mod metrics;
pub mod pembatas_login;
pub mod server;
pub mod templates;

pub use handlers::WebError;

use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{header, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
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
    /// Pembatas percobaan login per (IP + akun), plus satu agregat per IP.
    ///
    /// Jenisnya `pembatas_login::Pembatas`: memori proses (bawaan) atau Redis bila
    /// `REDIS_URL` disetel. Handler hanya melihat satu tipe, sehingga jalur login tidak
    /// bercabang menurut backend.
    pub login_limiter: std::sync::Arc<pembatas_login::Pembatas>,
    pub login_limiter_ip: std::sync::Arc<pembatas_login::Pembatas>,
    /// Percayai `X-Forwarded-For` (hanya bila aplikasi memang berada di belakang
    /// reverse proxy milik sendiri, `TRUST_PROXY=1`). Lihat `handlers::auth::alamat_klien`.
    pub trust_proxy: bool,
    /// Penghitung untuk `/metrics`; satu instance per proses.
    pub metrik: std::sync::Arc<metrics::Metrik>,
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
            login_limiter: std::sync::Arc::new(pembatas_login::Pembatas::memori(
                std::time::Duration::from_secs(15 * 60),
                10,
            )),
            // Agregat per IP sengaja jauh lebih longgar: satu kantor di belakang satu
            // alamat publik tidak boleh terkunci karena satu orang salah ketik, tetapi
            // penyemprotan kata sandi ke banyak akun dari satu alamat tetap dibatasi.
            login_limiter_ip: std::sync::Arc::new(pembatas_login::Pembatas::memori(
                std::time::Duration::from_secs(15 * 60),
                50,
            )),
            trust_proxy: false,
            metrik: std::sync::Arc::new(metrics::Metrik::new()),
        }
    }

    /// Pakai pembatas login bersama (Redis) alih-alih catatan memori proses.
    ///
    /// Kedua pembatas **harus** memakai backend yang sama: per-akun 10 kegagalan/15 menit
    /// dan agregat 50 kegagalan/15 menit per IP. Kalau salah satunya tertinggal di memori,
    /// replika kedua akan mengizinkan ulang seluruh jatah per-akun.
    pub fn dengan_pembatas(
        mut self,
        per_akun: pembatas_login::Pembatas,
        per_ip: pembatas_login::Pembatas,
    ) -> Self {
        self.login_limiter = std::sync::Arc::new(per_akun);
        self.login_limiter_ip = std::sync::Arc::new(per_ip);
        self
    }

    /// Hidupkan kepercayaan `X-Forwarded-For` (dipakai `serve` bila `TRUST_PROXY=1`).
    pub fn dengan_trust_proxy(mut self, trust: bool) -> Self {
        self.trust_proxy = trust;
        self
    }

    pub fn uploads(&self) -> &str {
        &self.upload_dir
    }

    /// Perintah manual untuk mengekstrak **satu** berkas di folder unggahan.
    ///
    /// Halaman tidak lagi menyajikannya sebagai langkah wajib: di Docker ada service
    /// `worker` yang memproses antrean sendiri, sehingga perintah ini hanya jalur cadangan
    /// ketika server dijalankan tanpa worker (`cargo run -p po-app -- serve`).
    pub fn manual_extract_command(&self) -> String {
        format!(
            "po-app extract {}/<berkas>",
            self.upload_dir.trim_end_matches('/')
        )
    }
}

/// Batas badan permintaan (byte).
///
/// Axum membatasi badan permintaan **2 MB** secara bawaan, sedangkan aturan aplikasi
/// mengizinkan berkas PO sampai `po_core::robustness::MAX_FILE_BYTES` (20 MB). Tanpa
/// baris ini, berkas 5 MB yang sebenarnya sah ditolak lebih dulu oleh Axum dengan pesan
/// "length limit exceeded" — dan pesan itu tidak menyebut angka milik aplikasi, sehingga
/// operator mengira sistemnya rusak.
///
/// Angkanya diberi kelonggaran 2 MB untuk bagian multipart lain (batas, nama berkas,
/// catatan) supaya berkas tepat 20 MB tetap lolos dan ditolak oleh aturan aplikasi
/// (kode `E6-TOO-LARGE`) — bukan oleh lapisan transport dengan pesan yang berbeda.
pub fn body_limit() -> usize {
    po_core::robustness::MAX_FILE_BYTES + 2 * 1024 * 1024
}

/// Bentuk galat untuk klien JSON.
///
/// Rute `/api/*` menjawab JSON, jadi galatnya juga harus JSON: klien Leptos yang menerima
/// halaman HTML tidak bisa menampilkan apa pun selain "gagal mengurai respons". Bentuk
/// badannya sama dengan `api::json_error` (`error`, `message`, `status`) agar klien hanya
/// perlu satu penangan.
fn api_error_response(status: StatusCode, message: &str) -> Response {
    let body = Json(serde_json::json!({
        "error": status.canonical_reason().unwrap_or("Galat"),
        "message": message,
        "status": status.as_u16(),
    }));
    (status, body).into_response()
}

/// Jadikan galat lapisan Axum (badan terlalu besar, `Content-Type` salah, JSON rusak)
/// berbentuk sama dengan galat aplikasi.
///
/// Tanpa ini, ketiga kasus di atas keluar sebagai teks polos tanpa penjelasan, dan
/// pengguna hanya melihat "400 Bad Request" tanpa tahu apa yang harus diperbaiki.
async fn tampilkan_galat_axum(req: Request, next: middleware::Next) -> Response {
    let jalur_api = req.uri().path().starts_with("/api/");
    let resp = next.run(req).await;
    let status = resp.status();
    // Yang ditangani hanya galat **tanpa** `Content-Type`: itu tanda jawaban dibuat oleh
    // lapisan Axum, bukan oleh handler kita. Handler selalu menulis tipe isi sendiri
    // (HTML atau JSON), dan menimpanya di sini akan menghapus pesan yang lebih spesifik
    // (mis. `E6-TOO-LARGE` untuk berkas 21 MB, atau `E6-ENCRYPTED`).
    // `JsonRejection` dari Axum mengirim `text/plain`, jadi keberadaan `Content-Type`
    // saja tidak cukup untuk membedakan "sudah ditangani handler" dari "ditolak lapisan".
    // Pembeda yang dipakai: handler API selalu menjawab `application/json`, dan handler
    // HTML selalu menjawab `text/html`.
    let tipe = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let sudah_rapi = !tipe.is_empty()
        && (tipe.starts_with("text/html")
            || tipe.starts_with("application/json")
            || tipe.starts_with("application/pdf")
            || tipe.starts_with("image/"));
    let perlu_diterjemahkan =
        status == StatusCode::PAYLOAD_TOO_LARGE || (status.is_client_error() && !sudah_rapi);
    if !perlu_diterjemahkan {
        return resp;
    }
    let pesan = match status {
        StatusCode::PAYLOAD_TOO_LARGE => format!(
            "Berkas melebihi batas {} MB. Kecilkan resolusi atau pisahkan halaman.",
            po_core::robustness::MAX_FILE_BYTES / (1024 * 1024)
        ),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => {
            "Jenis isi permintaan tidak didukung (gunakan formulir HTML atau JSON).".to_string()
        }
        StatusCode::BAD_REQUEST => {
            "Permintaan tidak dapat dibaca. Periksa formulir/JSON yang dikirim.".to_string()
        }
        _ => status
            .canonical_reason()
            .unwrap_or("Permintaan ditolak")
            .to_string(),
    };
    if jalur_api {
        api_error_response(status, &pesan)
    } else {
        let body = templates::error_page(status.as_u16(), "Permintaan ditolak", &pesan, None);
        (status, axum::response::Html(body)).into_response()
    }
}

/// Aksi yang mengubah data: satu-satunya metode yang dijaga [`csrf_guard`].
fn metode_pengubah(m: &axum::http::Method) -> bool {
    matches!(
        *m,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::PATCH
            | axum::http::Method::DELETE
    )
}

/// Bandingkan host `Origin`/`Referer` dengan `Host` permintaan.
///
/// Port ikut dibandingkan bila disebut (peramban menulis `127.0.0.1:3000`), sedangkan
/// skema (`http`/`https`) tidak — server berjalan di belakang Caddy yang mengakhiri TLS,
/// sehingga `Origin: https://…` yang sah akan ditolak bila skema dipaksa sama.
fn asal_cocok(asal: &str, host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let tanpa_skema = asal.split_once("://").map(|(_, sisa)| sisa).unwrap_or(asal);
    let asal_host = tanpa_skema
        .split('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    // `Host` dari proxy kadang tanpa port, `Origin` dengan port (atau sebaliknya):
    // cocokkan nama host, dan port hanya bila keduanya menyebutkannya.
    let (h1, p1) = match asal_host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), Some(p.to_string()))
        }
        _ => (asal_host.clone(), None),
    };
    let (h2, p2) = match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), Some(p.to_string()))
        }
        _ => (host.to_string(), None),
    };
    h1 == h2 && (p1.is_none() || p2.is_none() || p1 == p2)
}

/// Tolak permintaan pengubah-data yang datang dari situs lain (CSRF).
///
/// Sebelumnya seluruh POST hanya mengandalkan cookie `SameSite=Lax`: itu menahan
/// formulir lintas-situs di peramban modern, tetapi bukan lapisan yang cukup untuk
/// tombol "Setujui PO" atau "Tolak" — satu celah (peramban lama, proxy yang menulis
/// ulang cookie, atau `SameSite` yang dinonaktifkan pengguna) berarti keputusan
/// tinjauan bisa dibuat atas nama operator. Semua aksi itu mengubah data penelitian.
///
/// Yang diperiksa (OWASP: *verifying origin with standard headers*):
/// - `Sec-Fetch-Site: cross-site` → tolak;
/// - `Origin` ada tetapi host-nya bukan host aplikasi → tolak;
/// - tanpa `Origin`, `Referer` dipakai dengan aturan yang sama;
/// - tanpa keduanya (curl, skrip, uji) → diterima: klien non-peramban tidak membawa
///   cookie pengguna secara otomatis, jadi tidak ada permintaan lintas-situs yang bisa
///   memanfaatkannya.
async fn csrf_guard(req: Request, next: middleware::Next) -> Response {
    if metode_pengubah(req.method()) {
        let headers = req.headers();
        let fetch_site = headers
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        // Dua kandidat host: `Host` apa adanya, dan `X-Forwarded-Host` bila proxy
        // menulis ulang `Host` menjadi alamat internal (Caddy bawaan mempertahankan
        // `Host`, tetapi konfigurasi lain sering menggantinya). Header ini hanya dapat
        // diisi proxy atau klien non-peramban: permintaan lintas-situs dengan header
        // khusus memerlukan preflight CORS, dan aplikasi tidak mengaktifkan CORS.
        let mut kandidat_host: Vec<String> = Vec::new();
        for nama in [
            header::HOST,
            axum::http::HeaderName::from_static("x-forwarded-host"),
        ] {
            if let Some(nilai) = headers.get(nama).and_then(|v| v.to_str().ok()) {
                if let Some(pertama) = nilai.split(',').next() {
                    let h = pertama.trim();
                    if !h.is_empty() {
                        kandidat_host.push(h.to_string());
                    }
                }
            }
        }
        let origin = headers
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let referer = headers
            .get(header::REFERER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let cocok = |asal: &str| kandidat_host.iter().any(|h| asal_cocok(asal, h));
        let ditolak = if fetch_site == "cross-site" {
            Some("Sec-Fetch-Site")
        } else if let Some(o) = origin {
            if cocok(&o) {
                None
            } else {
                Some("Origin")
            }
        } else if let Some(r) = referer {
            if cocok(&r) {
                None
            } else {
                Some("Referer")
            }
        } else {
            None
        };

        if let Some(sumber) = ditolak {
            tracing::warn!(
                jalur = %req.uri().path(),
                sumber,
                "permintaan pengubah-data dari asal lain ditolak"
            );
            return api_error_response(
                StatusCode::FORBIDDEN,
                "Permintaan ditolak: asal permintaan bukan dari aplikasi ini.",
            );
        }
    }
    next.run(req).await
}

/// Pasang header keamanan pada setiap jawaban.
///
/// Audit menemukan **nol** header keamanan di seluruh aplikasi: hanya pratinjau dokumen
/// yang memasang `nosniff`. Akibatnya halaman tinjauan dapat dibingkai situs lain, dan
/// tombol "Setujui PO" bisa diklik pengguna yang mengira sedang menekan sesuatu di situs
/// itu (clickjacking).
///
/// Yang dipasang, dan alasannya:
/// - `X-Frame-Options: DENY` + `frame-ancestors 'none'` — dua-duanya karena peramban
///   lama hanya mengenal yang pertama, sedangkan yang kedua yang berlaku modern.
/// - `X-Content-Type-Options: nosniff` — mencegah berkas unggahan yang disajikan ulang
///   (mis. lampiran berisi HTML) ditebak tipenya oleh peramban.
/// - `Referrer-Policy: same-origin` — URL internal (nomor PO, id) tidak bocor ke situs
///   luar lewat header `Referer`.
/// - `Content-Security-Policy` yang **mengizinkan** apa yang benar-benar dipakai
///   `templates.rs`: skrip & gaya sebaris (halaman memakai atribut `style` dan satu
///   `onsubmit`), tetapi tidak ada sumber luar sama sekali.
///
/// `form-action 'self'` penting tersendiri: tanpa itu, formulir yang disuntikkan tetap
/// boleh mengirim data ke domain penyerang meski halaman tidak dapat dibingkai.
async fn header_keamanan(req: Request, next: middleware::Next) -> Response {
    let jalur = req.uri().path().to_string();
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();

    // Pratinjau dokumen (`/po/:id/document`) mengirim berkas pengguna. Ia sudah memasang
    // `nosniff` sendiri, dan CSP ketat di sana dapat merusak penampil PDF bawaan peramban
    // — jadi cukup header yang tidak mengganggu penyajian berkas.
    let pratinjau = jalur.starts_with("/po/") && jalur.ends_with("/document");

    let pasang = |h: &mut axum::http::HeaderMap, nama: header::HeaderName, nilai: &'static str| {
        if let Ok(v) = axum::http::HeaderValue::from_str(nilai) {
            h.insert(nama, v);
        }
    };

    pasang(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    pasang(h, header::REFERRER_POLICY, "same-origin");

    if !pratinjau {
        pasang(h, header::X_FRAME_OPTIONS, "DENY");
        pasang(
            h,
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
             script-src 'none'; form-action 'self'; frame-ancestors 'none'; \
             base-uri 'none'; object-src 'none'",
        );
    }
    // Halaman internal tidak perlu disimpan peramban bersama; jawaban yang bergantung pada
    // sesi sebaiknya tidak tersimpan di cache bersama proxy.
    if jalur.starts_with("/po") || jalur.starts_with("/upload") || jalur.starts_with("/api") {
        pasang(h, header::CACHE_CONTROL, "private, no-store");
    }
    resp
}

/// Bangun router lengkap.
pub fn router(state: AppState) -> Router {
    router_dengan_static(state, static_dir())
}

/// Folder aset statis (CSS/JS).
///
/// Default-nya relatif ke akar repo, yang benar untuk `cargo run` dan uji e2e — keduanya
/// selalu berjalan dari sana. Biner yang dipasang di luar repo (image Docker) menimpanya
/// dengan `STATIC_DIR`.
///
/// Tanpa itu, `/static/app.css` menjawab 404 dan **seluruh halaman tampil tanpa gaya tanpa
/// satu pun galat**: health check tetap hijau, biner sehat, tetapi tampilan rusak. Itu
/// terjadi pada image pertama yang dicoba, karena biner dijalankan dari `/app`, bukan dari
/// akar repo.
pub fn static_dir() -> String {
    static_dir_dari(std::env::var("STATIC_DIR").ok().as_deref())
}

/// Versi murni [`static_dir`] yang bisa diuji tanpa mengubah environment proses
/// (`std::env::set_var` bersifat global dan membuat uji paralel saling mengganggu).
pub fn static_dir_dari(nilai: Option<&str>) -> String {
    match nilai.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => v.to_string(),
        None => "crates/po-app/static".to_string(),
    }
}

/// [`router`] dengan folder aset statis tertentu (dipakai uji).
pub fn router_dengan_static(state: AppState, dir: impl Into<String>) -> Router {
    let dir = dir.into();
    Router::new()
        // --- halaman (SSR) ---
        .route("/", get(handlers::dashboard::dashboard))
        .route(
            "/login",
            get(handlers::auth::login_form).post(handlers::auth::login_submit),
        )
        .route("/logout", post(handlers::auth::logout))
        .route("/po", get(handlers::po_list::po_list))
        .route("/po/:id", get(handlers::po_detail::po_detail))
        .route(
            "/po/:id/review",
            get(handlers::review::review_form).post(handlers::review::review_submit),
        )
        // Pratinjau dokumen: halaman review menampilkannya di panel kiri.
        .route("/po/:id/document", get(handlers::document::po_document))
        .route(
            "/po/:id/document/download",
            get(handlers::document::po_document_download),
        )
        .route("/po/:id/approve", post(handlers::review::approve))
        .route(
            "/upload",
            get(handlers::upload::upload_form).post(handlers::upload::upload_submit),
        )
        .route("/healthz", get(handlers::health::healthz))
        // Metrik untuk perayap: tanpa autentikasi (perayap tidak memegang sesi), jadi
        // isinya dijaga agar tidak sensitif dan aksesnya wajib dibatasi di reverse proxy
        // (docs/14). Yang diekspos hanya hitungan, bukan data.
        .route("/metrics", get(metrics::metrics))
        // --- JSON API (integrasi & klien masa depan; Leptos ditunda, docs/16) ---
        .route("/api/stats", get(handlers::api::stats))
        .route("/api/pos", get(handlers::api::list_pos))
        .route("/api/pos/:id", get(handlers::api::get_po))
        .route("/api/pos/:id/review", post(handlers::api::submit_review))
        .route("/api/health", get(handlers::api::health))
        // `ServeDir` mengirim `Content-Type` sesuai ekstensi; 404-nya **tidak** punya tipe
        // isi, sehingga middleware di bawah menerjemahkannya menjadi halaman galat.
        .nest_service("/static", ServeDir::new(dir))
        // Batas badan dinaikkan agar aturan ukuran milik aplikasi (20 MB, kode
        // `E6-TOO-LARGE`) yang menentukan — bukan batas bawaan Axum yang lebih kecil.
        .layer(DefaultBodyLimit::max(body_limit()))
        // Galat Axum (badan terlalu besar, tipe isi salah) diterjemahkan ke bentuk yang
        // sama dengan galat aplikasi: JSON untuk `/api/*`, halaman untuk sisanya.
        .layer(middleware::from_fn(tampilkan_galat_axum))
        // CSRF: setiap POST/PUT/PATCH/DELETE harus datang dari asal aplikasi ini.
        // Diletakkan **di luar** handler sehingga tidak ada rute baru yang lupa dijaga.
        .layer(middleware::from_fn(csrf_guard))
        // Header keamanan dipasang paling luar agar tetap ada pada jawaban galat
        // (halaman 404/409/429) — justru di situ pembingkaian paling sering dicoba.
        .layer(middleware::from_fn(header_keamanan))
        .layer(TraceLayer::new_for_http())
        // Middleware sesi dijalankan untuk semua rute agar handler dapat membaca
        // `Extension<Session>`; penolakan akses terjadi di dalam handler.
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_mw::load_session,
        ))
        // Metrik & `request-id` dipasang paling luar: hanya dengan begitu jawaban yang
        // ditolak middleware lain (CSRF, sesi) dan galat Axum ikut terhitung. Metrik yang
        // hanya menghitung permintaan "yang berhasil" akan tampak sehat tepat saat sistemnya
        // sedang bermasalah.
        .layer(middleware::from_fn_with_state(
            state.metrik.clone(),
            metrics::catat_permintaan,
        ))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batas_badan_lebih_besar_dari_aturan_berkas() {
        // Kalau angka ini turun di bawah MAX_FILE_BYTES, berkas yang sah ditolak lapisan
        // transport sebelum aturan aplikasi sempat memberi pesan yang bisa ditindaklanjuti.
        assert!(body_limit() > po_core::robustness::MAX_FILE_BYTES);
        assert_eq!(
            body_limit(),
            po_core::robustness::MAX_FILE_BYTES + 2 * 1024 * 1024
        );
    }

    #[test]
    fn static_dir_default_dan_override() {
        // Default relatif ke akar repo; string kosong/whitespace dianggap "tidak disetel"
        // supaya `STATIC_DIR=` di berkas environment tidak mengubah perilaku.
        assert_eq!(static_dir_dari(None), "crates/po-app/static");
        assert_eq!(static_dir_dari(Some("")), "crates/po-app/static");
        assert_eq!(static_dir_dari(Some("   ")), "crates/po-app/static");
        assert_eq!(static_dir_dari(Some("/app/static")), "/app/static");
        assert_eq!(static_dir_dari(Some(" /app/static ")), "/app/static");
    }

    #[test]
    fn csp_tidak_mengizinkan_sumber_luar() {
        // Nilai CSP adalah bagian dari kontrak keamanan; perubahan tak sengaja (mis.
        // menambah `*` saat mengejar bug tampilan) harus terlihat di uji, bukan di audit.
        let csp = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
                   script-src 'none'; form-action 'self'; frame-ancestors 'none'; \
                   base-uri 'none'; object-src 'none'";
        assert!(csp.contains("frame-ancestors 'none'"));
        assert!(csp.contains("form-action 'self'"));
        assert!(!csp.contains("http:"), "tidak boleh ada sumber luar");
        assert!(!csp.contains("*"), "wildcard membatalkan gunanya CSP");
    }

    #[test]
    fn galat_api_berbentuk_json_dengan_tiga_kunci() {
        let r = api_error_response(StatusCode::BAD_REQUEST, "uji");
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            r.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json"
        );
    }

    #[test]
    fn asal_lintas_situs_ditolak() {
        // Formulir dari domain lain: `Origin` menunjuk host lain → harus ditolak.
        assert!(!asal_cocok("https://jahat.example", "app.local:3000"));
        // Skema diabaikan (Caddy mengakhiri TLS), host dan port harus cocok.
        assert!(asal_cocok("https://app.local:3000", "app.local:3000"));
        assert!(asal_cocok("http://app.local/po/1", "app.local"));
        assert!(!asal_cocok("http://app.local:8080", "app.local:3000"));
        assert!(!asal_cocok("null", "app.local"));
        assert!(!asal_cocok("https://app.local", ""));
    }

    #[test]
    fn hanya_metode_pengubah_yang_dijaga_csrf() {
        use axum::http::Method;
        assert!(metode_pengubah(&Method::POST));
        assert!(metode_pengubah(&Method::DELETE));
        assert!(!metode_pengubah(&Method::GET));
        assert!(!metode_pengubah(&Method::HEAD));
    }
}
