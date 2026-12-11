//! Metrik HTTP dan `request-id`.
//!
//! ## Mengapa ini ada
//!
//! `/healthz` menjawab "apakah server hidup". Ia tidak bisa menjawab pertanyaan yang muncul
//! lebih sering saat operasi: *seberapa banyak permintaan, dan berapa yang gagal?* Tanpa
//! angka, "server terasa lambat" hanya bisa dijawab dengan menebak, dan satu lonjakan 5xx
//! bisa selesai sebelum ada yang sempat memperhatikannya.
//!
//! Dua hal yang dikerjakan berkas ini:
//!
//! 1. **Penghitung** — jumlah permintaan per kelas status, umur proses, dan ukuran pembatas
//!    login (angka terakhir itu satu-satunya cara melihat kebocoran memori pembatas sebelum
//!    prosesnya mati).
//! 2. **`request-id`** — penanda per permintaan yang ditulis ke log **dan** ke header
//!    `x-request-id`. Tanpa ini, satu halaman galat yang dilaporkan operator tidak bisa
//!    dicocokkan dengan baris log mana pun, karena semua baris terlihat sama.
//!
//! ## Batas yang disengaja
//!
//! - Label status hanya **kelas** (`2xx`…`5xx`), bukan kode: kode per rute akan membuat
//!   kardinalitas meledak dan metriknya justru membebani server.
//! - Tidak ada label jalur, email, atau ID PO — metrik tidak boleh memuat data pribadi.
//! - `/metrics` **tidak** memakai autentikasi (perayap metrik tidak memegang sesi), jadi
//!   isinya dijaga agar tidak sensitif dan penyebarannya wajib dibatasi di reverse proxy
//!   (`docs/14`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Penanda permintaan, disimpan di `extensions` agar handler dapat menyebutnya bila perlu.
#[derive(Debug, Clone)]
pub struct IdPermintaan(pub String);

/// Penghitung yang hidup selama proses berjalan.
#[derive(Debug)]
pub struct Metrik {
    mulai: Instant,
    /// 0=2xx, 1=3xx, 2=4xx, 3=5xx, 4=lain (1xx, atau kode tak wajar).
    kelas: [AtomicU64; 5],
    total: AtomicU64,
    login_diblokir: AtomicU64,
    nomor: AtomicU64,
}

impl Default for Metrik {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrik {
    pub fn new() -> Self {
        Metrik {
            mulai: Instant::now(),
            kelas: Default::default(),
            total: AtomicU64::new(0),
            login_diblokir: AtomicU64::new(0),
            nomor: AtomicU64::new(0),
        }
    }

    /// Catat satu jawaban yang selesai.
    pub fn catat(&self, status: u16) {
        self.kelas[kelas_dari(status)].fetch_add(1, Ordering::Relaxed);
        self.total.fetch_add(1, Ordering::Relaxed);
    }

    /// Catat satu percobaan login yang ditolak pembatas.
    pub fn catat_login_diblokir(&self) {
        self.login_diblokir.fetch_add(1, Ordering::Relaxed);
    }

    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    /// Nomor urut berikutnya untuk `request-id`.
    fn nomor_berikut(&self) -> u64 {
        self.nomor.fetch_add(1, Ordering::Relaxed)
    }

    /// Isi `/metrics` dalam format eksposisi Prometheus (teks).
    ///
    /// `kunci_ip_akun` dan `kunci_ip` berasal dari pembatas login: kunci yang tumbuh tanpa
    /// batas adalah kebocoran memori, dan satu-satunya cara mengetahuinya sebelum proses
    /// mati adalah mengukurnya. Nilainya `None` bila pembatasnya di Redis — hitungannya
    /// bukan milik proses ini, dan melaporkan 0 akan berbohong.
    ///
    /// `mode` menyebut backend (`memori`/`redis`); `galat_redis` menghitung kejadian
    /// "Redis galat → jatuh ke memori", satu-satunya cara mengetahui perlindungan sedang
    /// berjalan setengah tanpa membuka log.
    pub fn render(
        &self,
        kunci_ip_akun: Option<usize>,
        kunci_ip: Option<usize>,
        mode: &str,
        galat_redis: u64,
    ) -> String {
        let kelas = |i: usize| self.kelas[i].load(Ordering::Relaxed);
        let mut s = String::with_capacity(1024);
        s.push_str(
            "# HELP po_uptime_detik Umur proses ini dalam detik.\n\
             # TYPE po_uptime_detik gauge\n",
        );
        s.push_str(&format!(
            "po_uptime_detik {}\n",
            self.mulai.elapsed().as_secs()
        ));
        s.push_str(
            "# HELP po_http_permintaan_total Permintaan HTTP yang selesai, per kelas status.\n\
             # TYPE po_http_permintaan_total counter\n",
        );
        s.push_str(&format!(
            "po_http_permintaan_total{{kelas=\"2xx\"}} {}\n",
            kelas(0)
        ));
        s.push_str(&format!(
            "po_http_permintaan_total{{kelas=\"3xx\"}} {}\n",
            kelas(1)
        ));
        s.push_str(&format!(
            "po_http_permintaan_total{{kelas=\"4xx\"}} {}\n",
            kelas(2)
        ));
        s.push_str(&format!(
            "po_http_permintaan_total{{kelas=\"5xx\"}} {}\n",
            kelas(3)
        ));
        s.push_str(&format!(
            "po_http_permintaan_total{{kelas=\"lain\"}} {}\n",
            kelas(4)
        ));
        s.push_str(
            "# HELP po_login_diblokir_total Percobaan login yang ditolak pembatas.\n\
             # TYPE po_login_diblokir_total counter\n",
        );
        s.push_str(&format!(
            "po_login_diblokir_total {}\n",
            self.login_diblokir.load(Ordering::Relaxed)
        ));
        s.push_str(
            "# HELP po_login_pembatas_mode Backend pembatas login yang aktif (1 = aktif).\n\
             # TYPE po_login_pembatas_mode gauge\n",
        );
        s.push_str(&format!("po_login_pembatas_mode{{mode=\"{mode}\"}} 1\n"));
        s.push_str(
            "# HELP po_login_pembatas_kunci Kunci pembatas login yang disimpan proses ini.\n\
             # TYPE po_login_pembatas_kunci gauge\n",
        );
        if let Some(n) = kunci_ip_akun {
            s.push_str(&format!(
                "po_login_pembatas_kunci{{jenis=\"ip_akun\"}} {n}\n"
            ));
        }
        if let Some(n) = kunci_ip {
            s.push_str(&format!("po_login_pembatas_kunci{{jenis=\"ip\"}} {n}\n"));
        }
        s.push_str(
            "# HELP po_login_pembatas_galat_total Kejadian Redis galat sehingga pembatas\
             jatuh ke catatan memori proses.\n\
             # TYPE po_login_pembatas_galat_total counter\n",
        );
        s.push_str(&format!("po_login_pembatas_galat_total {galat_redis}\n"));
        s
    }
}

/// Kelas status untuk label metrik.
fn kelas_dari(status: u16) -> usize {
    match status {
        200..=299 => 0,
        300..=399 => 1,
        400..=499 => 2,
        500..=599 => 3,
        _ => 4,
    }
}

/// Buat `request-id` yang unik dalam satu proses: waktu + nomor urut.
///
/// Bentuknya heksadesimal supaya aman sebagai nilai header tanpa penyandian tambahan. Yang
/// dibutuhkan bukan rahasia, melainkan **pembeda**: dua permintaan tidak boleh punya id sama.
pub fn buat_id(metrik: &Metrik) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}{:04x}", nanos, metrik.nomor_berikut() & 0xffff)
}

/// Middleware: beri id, hitung jawaban, dan catat satu baris log per permintaan.
///
/// Dipasang **paling luar** di router agar jawaban yang ditolak middleware lain (CSRF, sesi)
/// dan galat Axum ikut terhitung. Metrik yang hanya menghitung permintaan "yang berhasil"
/// akan tampak sehat tepat ketika sistemnya sedang bermasalah.
pub async fn catat_permintaan(
    State(metrik): State<std::sync::Arc<Metrik>>,
    mut req: Request,
    next: Next,
) -> Response {
    let id = buat_id(&metrik);
    req.extensions_mut().insert(IdPermintaan(id.clone()));
    // Hanya jalur, tanpa query string: `next=` dan kode galat tidak perlu masuk log metrik,
    // dan query bisa memuat apa pun yang dikirim pengguna.
    let jalur = req.uri().path().to_string();
    let metode = req.method().clone();

    let mut resp = next.run(req).await;
    let status = resp.status();
    metrik.catat(status.as_u16());

    if let Ok(nilai) = HeaderValue::from_str(&id) {
        resp.headers_mut().insert("x-request-id", nilai);
    }
    tracing::info!(
        request_id = %id,
        metode = %metode,
        jalur = %jalur,
        status = status.as_u16(),
        "permintaan selesai"
    );
    resp
}

/// `GET /metrics` — eksposisi teks untuk perayap metrik.
pub async fn metrics(State(state): State<crate::web::AppState>) -> impl IntoResponse {
    let isi = state.metrik.render(
        state.login_limiter.jumlah_kunci(),
        state.login_limiter_ip.jumlah_kunci(),
        state.login_limiter.mode(),
        state.login_limiter.galat_redis() + state.login_limiter_ip.galat_redis(),
    );
    // `version=0.0.4` adalah format eksposisi teks Prometheus; tanpa itu, perayap menebak.
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        isi,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn kelas_status_dipetakan() {
        assert_eq!(kelas_dari(200), 0);
        assert_eq!(kelas_dari(204), 0);
        assert_eq!(kelas_dari(302), 1);
        assert_eq!(kelas_dari(404), 2);
        assert_eq!(kelas_dari(429), 2);
        assert_eq!(kelas_dari(500), 3);
        assert_eq!(kelas_dari(503), 3);
        assert_eq!(kelas_dari(100), 4, "1xx tidak punya label sendiri");
    }

    /// Di Redis, jumlah kunci bukan milik proses ini. Melaporkan `0` akan membuat dasbor
    /// memperlihatkan "pembatas kosong" padahal justru sedang menyimpan hitungan.
    #[test]
    fn mode_redis_tidak_melaporkan_gauge_kunci() {
        let m = Metrik::new();
        let t = m.render(None, None, "redis", 4);
        assert!(
            t.contains("po_login_pembatas_mode{mode=\"redis\"} 1"),
            "{t}"
        );
        assert!(
            !t.contains("po_login_pembatas_kunci{"),
            "gauge kunci tidak boleh muncul sama sekali: {t}"
        );
        assert!(t.contains("po_login_pembatas_galat_total 4"), "{t}");
    }

    #[test]
    fn render_memuat_angka_yang_dicatat() {
        let m = Metrik::new();
        m.catat(200);
        m.catat(200);
        m.catat(404);
        m.catat(500);
        m.catat_login_diblokir();

        let t = m.render(Some(7), Some(3), "memori", 0);
        assert!(
            t.contains("po_http_permintaan_total{kelas=\"2xx\"} 2"),
            "{t}"
        );
        assert!(
            t.contains("po_http_permintaan_total{kelas=\"3xx\"} 0"),
            "{t}"
        );
        assert!(
            t.contains("po_http_permintaan_total{kelas=\"4xx\"} 1"),
            "{t}"
        );
        assert!(
            t.contains("po_http_permintaan_total{kelas=\"5xx\"} 1"),
            "{t}"
        );
        assert!(t.contains("po_login_diblokir_total 1"), "{t}");
        assert!(
            t.contains("po_login_pembatas_kunci{jenis=\"ip_akun\"} 7"),
            "{t}"
        );
        assert!(t.contains("po_login_pembatas_kunci{jenis=\"ip\"} 3"), "{t}");
        assert!(t.contains("# TYPE po_uptime_detik gauge"), "{t}");
        assert_eq!(m.total(), 4);
    }

    /// Metrik tidak boleh menjadi jalan bocornya data: setiap baris data harus diawali nama
    /// metrik kita, dan tidak boleh ada yang menyerupai data pribadi.
    #[test]
    fn render_tidak_memuat_data_yang_tidak_perlu() {
        let m = Metrik::new();
        m.catat(200);
        let t = m.render(Some(0), Some(0), "memori", 0);
        for baris in t.lines().filter(|b| !b.starts_with('#') && !b.is_empty()) {
            assert!(
                baris.starts_with("po_"),
                "baris tak dikenal di /metrics: {baris}"
            );
        }
        let kecil = t.to_lowercase();
        for terlarang in ["email", "password", "token", "cookie", "user_id"] {
            assert!(!kecil.contains(terlarang), "/metrics memuat '{terlarang}'");
        }
    }

    #[test]
    fn id_permintaan_unik_dan_aman_untuk_header() {
        let m = Metrik::new();
        let a = buat_id(&m);
        let b = buat_id(&m);
        assert_ne!(a, b, "dua permintaan tidak boleh punya id yang sama");
        assert!(
            HeaderValue::from_str(&a).is_ok(),
            "id harus sah sebagai header: {a}"
        );
    }

    /// Middleware memberi `x-request-id`, menghitung jawaban **termasuk** yang gagal, dan
    /// meneruskan jawaban apa adanya.
    #[tokio::test]
    async fn middleware_memberi_id_dan_menghitung_semua_kelas() {
        use axum::body::Body;
        use axum::http::{Request as HttpRequest, StatusCode};
        use axum::middleware::from_fn_with_state;
        use axum::routing::get;
        use axum::Router;
        use tower::ServiceExt;

        let metrik = Arc::new(Metrik::new());
        let app: Router = Router::new()
            .route("/ok", get(|| async { "ok" }))
            .route(
                "/gagal",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
            )
            .layer(from_fn_with_state(metrik.clone(), catat_permintaan));

        let r1 = app
            .clone()
            .oneshot(HttpRequest::get("/ok").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::OK);
        let id1 = r1
            .headers()
            .get("x-request-id")
            .expect("header x-request-id wajib ada")
            .to_str()
            .unwrap()
            .to_string();

        let r2 = app
            .clone()
            .oneshot(HttpRequest::get("/gagal").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let id2 = r2
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert_ne!(id1, id2, "id harus berbeda antarpermintaan");

        // Jawaban 404 dari router juga ikut terhitung (permintaan ketiga).
        let r3 = app
            .oneshot(HttpRequest::get("/tidak-ada").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r3.status(), StatusCode::NOT_FOUND);

        let isi = metrik.render(Some(0), Some(0), "memori", 0);
        assert!(
            isi.contains("po_http_permintaan_total{kelas=\"2xx\"} 1"),
            "{isi}"
        );
        assert!(
            isi.contains("po_http_permintaan_total{kelas=\"4xx\"} 1"),
            "{isi}"
        );
        assert!(
            isi.contains("po_http_permintaan_total{kelas=\"5xx\"} 1"),
            "{isi}"
        );
        assert_eq!(metrik.total(), 3);
    }
}
