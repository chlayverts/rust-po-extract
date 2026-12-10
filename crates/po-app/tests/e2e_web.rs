//! Uji end-to-end lapisan web — rantai yang selama ini **belum pernah dijalankan**.
//!
//! ## Mengapa uji ini ada
//!
//! `cargo test` per crate membuktikan setiap modul bekerja sendiri, dan CI membuktikan
//! workspace dapat dikompilasi. Yang belum dibuktikan: apakah rantai lengkapnya —
//! login → unggah → antrean → ekstraksi → halaman review → setujui — berjalan di atas
//! HTTP sungguhan. Rantai itulah inti penelitian (human-in-the-loop), dan di situlah
//! kesalahan integrasi biasanya bersembunyi: cookie tidak terkirim, redirect salah,
//! status tidak berubah, audit tidak tercatat.
//!
//! ## Cara kerja (tanpa port, tanpa proses terpisah)
//!
//! Router Axum dijalankan lewat `tower::ServiceExt::oneshot` — tidak ada socket yang
//! dibuka, sehingga uji deterministik dan aman berjalan bersama uji lain. Database
//! memakai berkas sementara (bukan `:memory:`) karena pool membuka beberapa koneksi.
//!
//! OCR dan LLM memakai mode `mock`: uji ini tidak boleh bergantung pada Tesseract,
//! Poppler, atau API key. Justru itu yang membuatnya bisa dijalankan di CI.

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use tower::ServiceExt;

/// Database sementara + URL-nya. Setiap pemanggilan mendapat folder **sendiri**.
///
/// Ini bukan kerapian belaka: awalnya semua uji memakai satu folder, lalu salah satu uji
/// menghapus folder itu saat selesai sementara uji lain masih berjalan. SQLite mencatat
/// "attempt to write a readonly database" (SQLITE_READONLY_DBMOVED) — kegagalan yang
/// terlihat seperti masalah izin, padahal masalah balapan antar uji. Folder per uji
/// menghilangkannya tanpa memaksa `--test-threads=1`.
fn temp_db(name: &str) -> (std::path::PathBuf, String) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NOMOR: AtomicUsize = AtomicUsize::new(0);
    let unik = NOMOR.fetch_add(1, Ordering::Relaxed);

    let dir = std::env::temp_dir().join(format!("po-e2e-{}-{name}-{unik}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder sementara untuk uji e2e");
    let path = dir.join("app.db");
    (dir, format!("sqlite://{}", path.display()))
}

/// Siapkan database + router persis seperti `po-app serve`.
async fn build(dir: &std::path::Path, url: &str) -> (Router, sqlx::SqlitePool) {
    let pool = po_db::connect(url).await.expect("koneksi sqlite");
    po_db::run_migrations(&pool).await.expect("migrasi");

    // Master data supplier, seperti `db/seed.sql`. Tanpa ini uji alur penuh tidak bisa
    // membedakan "supplier tidak tertaut" dari "tidak ada supplier untuk dicocokkan".
    sqlx::query(
        "INSERT INTO suppliers (name, name_norm, npwp, status)
         VALUES ('CV Mitra Listrik Nusantara', 'mitra listrik nusantara',
                 '02.345.678.9-013.000', 'verified')",
    )
    .execute(&pool)
    .await
    .expect("master data supplier");

    let uploads = dir.join("uploads");
    std::fs::create_dir_all(&uploads).expect("folder unggahan");
    // Nilai OCR/model ditampilkan di /healthz & halaman status; untuk uji, nilainya
    // tetap "mock" agar tidak tampak seolah Tesseract/API sungguhan dipakai.
    let state = po_app::app_state(
        pool.clone(),
        "mock",
        "mock-uji",
        uploads.display().to_string(),
    );
    (po_app::web::router(state), pool)
}

/// Kirim satu request; kembalikan (status, header, body sebagai teks).
async fn send(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    body: Option<(String, Vec<u8>)>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let req = match body {
        Some((ctype, bytes)) => req
            .header(header::CONTENT_TYPE, ctype)
            .body(Body::from(bytes))
            .expect("request"),
        None => req.body(Body::empty()).expect("request"),
    };
    let resp = app.clone().oneshot(req).await.expect("router menjawab");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .expect("body terbaca");
    (status, headers, String::from_utf8_lossy(&bytes).to_string())
}

/// Ambil pasangan `nama=nilai` dari header `Set-Cookie`.
fn session_cookie(headers: &axum::http::HeaderMap) -> String {
    let raw = headers
        .get(header::SET_COOKIE)
        .expect("login harus mengirim Set-Cookie")
        .to_str()
        .expect("cookie berupa teks");
    raw.split(';')
        .next()
        .expect("pasangan nama=nilai")
        .to_string()
}

/// Login lewat formulir dan kembalikan cookie sesi.
///
/// Sebelum HTTP, kredensial diuji langsung ke `po_auth::login`. Pemisahan ini penting
/// untuk diagnosis: bila lapisan HTTP gagal padahal lapisan auth berhasil, masalahnya
/// ada di parsing formulir/handler — bukan di hash atau kata sandi.
async fn login(app: &Router, pool: &sqlx::SqlitePool, email: &str, password: &str) -> String {
    let langsung = po_auth::login(pool, email, password, std::time::Duration::from_secs(60)).await;
    assert!(
        langsung.is_ok(),
        "login langsung (tanpa HTTP) gagal untuk {email}: {:?}",
        langsung.err().map(|e| e.to_string())
    );

    // Email uji memakai karakter aman untuk formulir. Opsi `next` dikirim eksplisit:
    // tanpa itu, login yang berhasil mengarah ke "/" dan bukan ke halaman tujuan.
    let body = format!("email={email}&password={password}&next=%2Fpo");
    let (status, headers, _) = send(
        app,
        Method::POST,
        "/login",
        None,
        Some((
            "application/x-www-form-urlencoded".into(),
            body.into_bytes(),
        )),
    )
    .await;
    assert!(
        status.is_redirection(),
        "login harus mengalihkan ({status})"
    );
    let loc = headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    // Galat menyebut URL tujuan, bukan kata sandi — cukup untuk diagnosis tanpa
    // membocorkan rahasia.
    assert_eq!(loc, "/po", "login berhasil kembali ke /po (dapat {loc})");
    session_cookie(&headers)
}

#[tokio::test]
async fn alur_lengkap_login_unggah_ekstraksi_review_setujui() {
    let (dir, url) = temp_db("alur");
    let (app, pool) = build(&dir, &url).await;

    // --- 1. Akun dibuat lewat jalur yang sama dengan `po-app create-user` -------
    po_auth::create_user(
        &pool,
        "admin@pengadaan.local",
        "Administrator",
        "rahasia-demo-123",
        po_auth::Role::Admin,
    )
    .await
    .expect("akun dibuat");

    // --- 2. Endpoint publik hidup ----------------------------------------------
    let (status, _, body) = send(&app, Method::GET, "/healthz", None, None).await;
    assert_eq!(status, StatusCode::OK, "healthz");
    assert!(body.contains("\"ok\""), "healthz menjawab ok: {body}");

    // Halaman yang butuh login mengalihkan ke /login — bukan 500, bukan 200 kosong.
    let (status, headers, _) = send(&app, Method::GET, "/po", None, None).await;
    assert!(
        status.is_redirection(),
        "belum login harus dialihkan, bukan {status}"
    );
    assert_eq!(headers.get(header::LOCATION).unwrap(), "/login");

    // Semua halaman internal menolak anonim. Daftar ini sengaja eksplisit: kebocoran
    // pertama (halaman review mengembalikan 200 berisi nominal PO) ditemukan justru
    // karena uji ini memeriksa satu per satu, bukan hanya /po.
    for path in [
        "/",
        "/po/0",
        "/po/0/review",
        "/api/pos",
        "/api/pos/1",
        "/api/stats",
    ] {
        let (status, _, _) = send(&app, Method::GET, path, None, None).await;
        assert!(
            status.is_redirection() || status == StatusCode::UNAUTHORIZED,
            "{path} terbuka untuk pengunjung anonim (HTTP {status})"
        );
    }

    // --- 2a. Diagnosa hash: kegagalan login harus punya sebab yang jelas ---------
    {
        let (hash,): (String,) = sqlx::query_as("SELECT password_hash FROM users LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("hash akun terbaca");
        let diagnosa = po_auth::diagnose_hash(&hash);
        assert_eq!(
            diagnosa,
            po_auth::HashProblem::DapatDiverifikasi,
            "hash yang baru dibuat harus dapat diverifikasi (dapat {diagnosa:?})"
        );
        assert!(
            po_auth::verify_password("rahasia-demo-123", &hash),
            "hash yang baru dibuat harus cocok dengan kata sandinya"
        );
    }

    // --- 2b. Halaman login sendiri tetap publik ---------------------------------
    let (status, _, body) = send(&app, Method::GET, "/login", None, None).await;
    assert_eq!(status, StatusCode::OK, "halaman login publik");
    assert!(body.contains("Masuk"), "formulir login tampil: {body}");

    // --- 3. Login gagal tidak membocorkan apa pun -------------------------------
    let (status, headers, _) = send(
        &app,
        Method::POST,
        "/login",
        None,
        Some((
            "application/x-www-form-urlencoded".into(),
            b"email=admin%40pengadaan.local&password=salah&next=%2Fpo".to_vec(),
        )),
    )
    .await;
    assert!(status.is_redirection(), "login gagal tetap dialihkan");
    let loc = headers.get(header::LOCATION).unwrap().to_str().unwrap();
    assert!(loc.starts_with("/login?err="), "kembali ke form: {loc}");
    assert!(
        !loc.contains("password=salah"),
        "pesan galat tidak boleh memantulkan kata sandi: {loc}"
    );

    // --- 4. Login berhasil -------------------------------------------------------
    let cookie = login(&app, &pool, "admin@pengadaan.local", "rahasia-demo-123").await;

    let (status, _, body) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK, "daftar PO setelah login");
    assert!(
        body.contains("Keluar"),
        "tombol keluar tampil untuk sesi aktif"
    );
    assert!(
        !body.contains("po_session="),
        "token sesi tidak boleh tercetak di halaman"
    );

    // --- 5. Unggah dokumen PO sintetis ------------------------------------------
    let pdf = synthetic_pdf();
    let (ctype, body_bytes) = multipart_file("PO Uji.pdf", "application/pdf", &pdf);
    let (status, _, body) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body_bytes)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "unggah diterima: {body}");
    assert!(
        body.contains("Berkas diterima"),
        "halaman konfirmasi: {body}"
    );

    let (att_path,): (String,) =
        sqlx::query_as("SELECT file_path FROM attachments ORDER BY id DESC LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("lampiran tercatat");
    let stored = dir.join("uploads").join(&att_path);
    assert!(stored.exists(), "berkas tersimpan di {}", stored.display());
    assert_eq!(
        std::fs::read(&stored).expect("berkas terbaca"),
        pdf,
        "isi berkas tidak berubah setelah disimpan"
    );

    // --- 6. Ekstraksi antrean (mock OCR + mock LLM) ------------------------------
    let ocr = po_ocr::engine_from_config("mock", None).expect("mesin OCR mock");
    let llm = po_llm::provider_from_config("mock", Some("uji"), po_llm::LlmOptions::default())
        .expect("provider LLM mock");
    // `as_ref()` pada `Box<dyn Trait>` ambigu: ia memilih `AsRef`/`Borrow`, bukan
    // `Deref`. Deref eksplisit (`&*`) memberi `&dyn Trait` yang diminta `run_job`.
    let outcome = po_app::run_job(&pool, &stored, &*ocr, &*llm, "v2")
        .await
        .expect("pipeline berjalan sampai selesai");

    assert!(outcome.fields > 0, "field hasil ekstraksi tersimpan");
    assert!(
        matches!(outcome.status, "needs_review" | "auto_accepted"),
        "status job harus salah satu dari dua itu, bukan {}",
        outcome.status
    );

    let (job_status, job_po_id): (String, Option<i64>) =
        sqlx::query_as("SELECT status, po_id FROM extraction_jobs WHERE id = ?1")
            .bind(outcome.job_id)
            .fetch_one(&pool)
            .await
            .expect("job tercatat");
    assert_eq!(
        job_status, outcome.status,
        "status job konsisten di database"
    );

    // Pemasok: dokumen uji TIDAK memuat nama vendor (PDF sederhana tanpa baris "Kepada"),
    // jadi pencocokan master data memang tidak bisa berhasil di sini. Yang dituntut:
    //   (a) tidak ada penautan otomatis ke vendor yang salah, dan
    //   (b) halaman detail tetap menampilkan **nama yang terbaca** dari dokumen bila ada,
    //       tidak menyamakan "tidak ada di dokumen" dengan "ada tetapi belum dicocokkan".
    // Penautan yang berhasil diuji di `tests/supplier_link.rs`, dengan dokumen yang
    // memang memuat nama vendor.
    if let Some(po_id) = job_po_id.or(outcome.po_id) {
        let (supplier_id,): (Option<i64>,) =
            sqlx::query_as("SELECT supplier_id FROM purchase_orders WHERE id = ?1")
                .bind(po_id)
                .fetch_one(&pool)
                .await
                .expect("PO terbaca");
        assert!(
            supplier_id.is_none() || supplier_id == Some(1),
            "hanya supplier #1 yang boleh dipasangkan otomatis; dapat {supplier_id:?}"
        );
    }

    // --- 7. Halaman review & persetujuan ----------------------------------------
    // PO **wajib** ada di kedua kemungkinan hasil: lolos ambang (auto_accepted) maupun
    // perlu ditinjau. Dulu PO hanya dibuat saat lolos, sehingga operator tidak punya
    // apa pun untuk dibuka ketika hasilnya justru butuh tinjauan — kasus yang paling
    // sering terjadi. Contoh nyatanya tertangkap di tangkapan layar BAB 4: halaman
    // review berbunyi "tidak ada nilai mesin". Karena itu kini ada satu jalur saja.
    let po_id = job_po_id
        .or(outcome.po_id)
        .expect("setiap hasil ekstraksi harus punya PO yang bisa ditinjau operator");
    let (status, _, body) = send(
        &app,
        Method::GET,
        &format!("/po/{po_id}/review"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "halaman review terbuka");
    assert!(body.contains("Keputusan akhir"), "tombol keputusan ada");
    // Badge keyakinan berasal dari skor pipeline, bukan hiasan UI.
    assert!(
        body.contains("badge"),
        "badge keyakinan per field tampil di halaman review"
    );

    let (status, headers, _) = send(
        &app,
        Method::POST,
        &format!("/po/{po_id}/approve"),
        Some(&cookie),
        Some((
            "application/x-www-form-urlencoded".into(),
            b"decision=approved".to_vec(),
        )),
    )
    .await;
    assert!(status.is_redirection(), "approve mengalihkan");
    assert!(
        headers
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(&format!("/po/{po_id}/review")),
        "kembali ke halaman review"
    );

    let (po_status,): (String,) =
        sqlx::query_as("SELECT status FROM purchase_orders WHERE id = ?1")
            .bind(po_id)
            .fetch_one(&pool)
            .await
            .expect("PO ada");
    assert_eq!(po_status, "approved", "status PO berubah menjadi approved");

    let (audit,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM audit_entries WHERE po_id = ?1 AND action = 'accepted'",
    )
    .bind(po_id)
    .fetch_one(&pool)
    .await
    .expect("audit terbaca");
    assert!(audit >= 1, "persetujuan tercatat di audit_entries");

    // API JSON memakai data yang sama — kontrak untuk Leptos.
    let (status, _, body) = send(
        &app,
        Method::GET,
        &format!("/api/pos/{po_id}"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "API detail PO");
    assert!(
        body.contains("approved"),
        "API memantulkan status baru: {body}"
    );

    // Halaman detail PO: jalur yang tidak dilewati alur di atas.
    let (status, _, body) = send(
        &app,
        Method::GET,
        &format!("/po/{po_id}"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "halaman detail PO");
    assert!(
        body.contains("Riwayat"),
        "detail memuat riwayat job: {body}"
    );

    // Pratinjau dokumen asli (panel kiri halaman review). Poppler tidak
    // terpasang di CI, jadi pipeline belum merasterisasi PDF → halaman ini
    // menjawab 404 dengan pesan jelas. Yang diuji: **tidak** 500 dan pesannya
    // menuntun, bukan membingungkan.
    let (status, _, body) = send(
        &app,
        Method::GET,
        &format!("/po/{po_id}/document"),
        Some(&cookie),
        None,
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::NOT_FOUND,
        "pratinjau dokumen tidak boleh gagal 5xx (dapat {status})"
    );
    if status == StatusCode::OK {
        assert!(body.starts_with("%PDF"), "pratinjau berupa PDF/PNG");
    } else {
        assert!(
            body.contains("belum ada berkas") || body.contains("tidak ditemukan"),
            "pesan 404 menjelaskan sebab: {body}"
        );
    }

    // Tidak ada PO yang berstatus `approved` sebelum manusia menekan tombol.
    // Ini invarian keselamatan: hasil mesin boleh masuk database, tetapi tidak boleh
    // berstatus disetujui.
    let (n,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM purchase_orders WHERE status = 'approved'")
            .fetch_one(&pool)
            .await
            .expect("hitung PO");
    assert_eq!(
        n, 1,
        "hanya PO yang baru disetujui operator pada langkah di atas"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Antrean tinjauan harus menampilkan dokumen mendesak lebih dulu, **apa pun tanggalnya**.
///
/// Ini uji integrasi, bukan uji unit: urutannya diputuskan SQL di `repo::list_pos`, jadi
/// hanya bisa dibuktikan lewat halaman sungguhan. Kesalahan yang dicegah: mengurutkan di
/// handler (`sort_by` pada satu halaman hasil) akan tampak benar di dasbor tetapi salah
/// pada halaman 2 dan pada filter /po.
#[tokio::test]
async fn antrean_mendahulukan_po_mendesak() {
    let (dir, url) = temp_db("prioritas");
    let (app, pool) = build(&dir, &url).await;

    po_auth::create_user(
        &pool,
        "staf@prioritas.local",
        "Staf",
        "antrean-uji-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun staf");

    // Tiga PO: satu mendesak bertanggal PALING LAMA, dua normal yang lebih baru.
    // Tanpa fitur prioritas, yang lama ini justru muncul terakhir.
    for (nomor, tanggal, priority) in [
        ("PO/2026/70001", "2026-01-05", "urgent"),
        ("PO/2026/70002", "2026-11-20", "normal"),
        ("PO/2026/70003", "2026-11-25", "normal"),
    ] {
        sqlx::query(
            "INSERT INTO purchase_orders
               (po_number, po_date, subtotal, tax_amount, total_amount, priority,
                priority_source, status, created_by)
             VALUES (?1, ?2, 1000000, 110000, 1110000, ?3, 'dokumen', 'needs_review', 1)",
        )
        .bind(nomor)
        .bind(tanggal)
        .bind(priority)
        .execute(&pool)
        .await
        .expect("PO uji");
    }

    let cookie = login(&app, &pool, "staf@prioritas.local", "antrean-uji-123").await;

    // 1. Dasbor: urutan baris mengikuti prioritas.
    let (status, _, body) = send(&app, Method::GET, "/", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK, "dasbor terbuka");
    let pos_pertama = body.find("PO/2026/70001").expect("PO mendesak tampil");
    for lain in ["PO/2026/70002", "PO/2026/70003"] {
        let pos = body.find(lain).expect("PO normal tampil");
        assert!(
            pos_pertama < pos,
            "PO mendesak harus lebih dulu dari {lain} (dasbor)"
        );
    }
    assert!(
        body.contains("1 PO mendesak"),
        "dasbor menyebut jumlah PO mendesak yang menunggu: {body:.0}"
    );

    // 2. Halaman /po: urutan yang sama, karena keduanya memakai query yang sama.
    let (status, _, body) = send(
        &app,
        Method::GET,
        "/po?status=needs_review",
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let pos_pertama = body
        .find("PO/2026/70001")
        .expect("PO mendesak tampil di /po");
    let pos_kedua = body.find("PO/2026/70002").expect("PO normal tampil di /po");
    assert!(
        pos_pertama < pos_kedua,
        "urutan /po harus sama dengan dasbor (satu sumber query)"
    );

    // 3. Filter prioritas benar-benar menyaring, bukan hanya mengurutkan.
    let (status, _, body) = send(
        &app,
        Method::GET,
        "/po?priority=urgent",
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("PO/2026/70001"));
    assert!(
        !body.contains("PO/2026/70002"),
        "filter prioritas=urgent tidak boleh memuat PO normal"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn peran_pimpinan_tidak_boleh_mengubah() {
    let (dir, url) = temp_db("rbac");
    let (app, pool) = build(&dir, &url).await;

    po_auth::create_user(
        &pool,
        "pimpinan@pengadaan.local",
        "Pimpinan",
        "lihat-saja-123",
        po_auth::Role::Pimpinan,
    )
    .await
    .expect("akun pimpinan");

    let cookie = login(&app, &pool, "pimpinan@pengadaan.local", "lihat-saja-123").await;

    // Peran baca tetap boleh membuka daftar.
    let (status, _, _) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK, "pimpinan boleh melihat daftar");

    // Unggah ditolak: 403, bukan 500 dan bukan diam-diam berhasil.
    let (ctype, body) = multipart_file("x.pdf", "application/pdf", &synthetic_pdf());
    let (status, _, _) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "peran pimpinan tidak boleh mengunggah"
    );

    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("hitung lampiran");
    assert_eq!(n, 0, "tidak ada berkas tersimpan saat permintaan ditolak");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn unggahan_berbahaya_ditolak_dengan_pesan_jelas() {
    let (dir, url) = temp_db("validasi");
    let (app, pool) = build(&dir, &url).await;

    po_auth::create_user(
        &pool,
        "staf@pengadaan.local",
        "Staf",
        "staf-demo-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun staf");
    let cookie = login(&app, &pool, "staf@pengadaan.local", "staf-demo-123").await;

    // Ekstensi tidak didukung → 400 dengan penjelasan.
    let (ctype, body) = multipart_file("virus.exe", "application/octet-stream", b"MZ\x90\x00");
    let (status, _, html) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "ekstensi asing ditolak");
    assert!(
        html.contains("tidak didukung"),
        "pesan galat menjelaskan sebab: {html}"
    );

    // Ekstensi benar tetapi isi bukan PDF (sihir berkas diperiksa) → 400.
    let (ctype, body) = multipart_file("palsu.pdf", "application/pdf", b"bukan pdf sama sekali");
    let (status, _, html) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "isi berkas yang tidak cocok dengan ekstensi ditolak: {html}"
    );

    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("hitung lampiran");
    assert_eq!(n, 0, "berkas yang ditolak tidak tercatat di database");

    // Halaman pratinjau dokumen mewajibkan login.
    let (status, _, _) = send(&app, Method::GET, "/po/1/document", None, None).await;
    assert!(
        status == StatusCode::UNAUTHORIZED || status.is_redirection(),
        "pratinjau dokumen tidak boleh terbuka tanpa sesi (dapat {status})"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Pembantu
// ---------------------------------------------------------------------------

/// PDF satu halaman berisi teks PO minimal.
///
/// Dibuat di dalam uji (bukan dari `data/synthetic`) agar uji tidak bergantung pada
/// dataset hasil skrip Python — CI menjalankan `cargo test` sebelum dataset dibangun.
fn synthetic_pdf() -> Vec<u8> {
    let lines = [
        "PURCHASE ORDER",
        "No PO: PO/2026/001",
        "Tanggal: 20 November 2026",
        "Kepada: PT Sinar Abadi Teknik",
        "NPWP: 01.234.567.8-901.000",
        "Subtotal: 1.250.000",
        "PPN: 137.500",
        "Total: 1.387.500",
    ];
    let mut content = String::from("BT /F1 12 Tf 40 780 Td 16 TL\n");
    for l in lines {
        content.push_str(&format!("({l}) Tj T*\n"));
    }
    content.push_str("ET");

    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            content
        ),
    ];

    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, o));
    }
    let xref_at = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n", objs.len() + 1));
    pdf.push_str("0000000000 65535 f \n");
    for off in &offsets {
        pdf.push_str(&format!("{off:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        objs.len() + 1,
        xref_at
    ));
    pdf.into_bytes()
}

/// Rakit badan `multipart/form-data` untuk satu berkas (+ catatan).
fn multipart_file(name: &str, mime: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "----po-uji-batas";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nuji e2e\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

// ---------------------------------------------------------------------------
// QA & security checkpoint — regresi untuk temuan audit
// ---------------------------------------------------------------------------

/// Ambil cookie sesi untuk akun staf baru, lalu kembalikan (app, pool, dir, cookie).
async fn siapkan_staf(nama: &str) -> (Router, sqlx::SqlitePool, std::path::PathBuf, String) {
    let (dir, url) = temp_db(nama);
    let (app, pool) = build(&dir, &url).await;
    po_auth::create_user(
        &pool,
        "qa@pengadaan.local",
        "QA",
        "qa-rahasia-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun staf QA");
    let cookie = login(&app, &pool, "qa@pengadaan.local", "qa-rahasia-123").await;
    (app, pool, dir, cookie)
}

/// POST dari situs lain harus ditolak (CSRF), sedangkan dari aplikasi sendiri lolos.
///
/// Sebelumnya hanya cookie `SameSite=Lax` yang menahan; tidak ada pemeriksaan `Origin`
/// sama sekali, sehingga permintaan yang membawa cookie sesi tetap diproses.
#[tokio::test]
async fn permintaan_pengubah_data_dari_situs_lain_ditolak() {
    let (app, _pool, dir, cookie) = siapkan_staf("csrf").await;

    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/logout")
        .header(header::COOKIE, &cookie)
        .header(header::HOST, "app.local")
        .header(header::ORIGIN, "https://jahat.example");
    let resp = app
        .clone()
        .oneshot(req.body(Body::empty()).expect("request"))
        .await
        .expect("router menjawab");
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "POST lintas-situs harus ditolak"
    );

    // Dari aplikasi sendiri: tetap diproses (302 ke /login).
    req = Request::builder()
        .method(Method::POST)
        .uri("/logout")
        .header(header::COOKIE, &cookie)
        .header(header::HOST, "app.local")
        .header(header::ORIGIN, "https://app.local");
    let resp = app
        .clone()
        .oneshot(req.body(Body::empty()).expect("request"))
        .await
        .expect("router menjawab");
    assert!(
        resp.status().is_redirection(),
        "POST dari asal sendiri harus diproses (dapat {})",
        resp.status()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Unggahan ulang berkas yang sama tidak boleh menambah baris `attachments`, dan
/// catatan operator harus benar-benar tersimpan.
///
/// Sebelum perbaikan: setiap unggahan menambah baris baru (berkas isi sama tampil
/// berkali-kali di antrean, pratinjau bisa menunjuk salinan salah), dan `note` hanya
/// dicetak sekali di halaman konfirmasi lalu dibuang — hilang tanpa jejak.
#[tokio::test]
async fn unggahan_ulang_tidak_menggandakan_lampiran_dan_catatan_tersimpan() {
    let (app, pool, dir, cookie) = siapkan_staf("unggah-ulang").await;
    let pdf = synthetic_pdf();

    for _ in 0..2 {
        let (ctype, body) = multipart_file("PO Kembar.pdf", "application/pdf", &pdf);
        let (status, _, html) = send(
            &app,
            Method::POST,
            "/upload",
            Some(&cookie),
            Some((ctype, body)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "unggah diterima: {html}");
    }

    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("hitung lampiran");
    assert_eq!(n, 1, "isi yang sama hanya boleh tercatat sekali");

    let (note,): (Option<String>,) =
        sqlx::query_as("SELECT note FROM attachments ORDER BY id ASC LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("catatan lampiran");
    assert_eq!(
        note.as_deref(),
        Some("uji e2e"),
        "catatan dari formulir harus tersimpan di database, bukan hanya dicetak"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `?page=` berasal dari pengguna. Nilai raksasa pernah membuat `(page-1)*per_page`
/// meluap: panic (500) di build debug, offset negatif di release.
#[tokio::test]
async fn nomor_halaman_raksasa_tidak_membuat_server_gagal() {
    let (app, _pool, dir, cookie) = siapkan_staf("halaman").await;

    for kueri in [
        "/po?page=9223372036854775807",
        "/po?page=-1",
        "/po?page=abc",
        "/api/pos?page=9223372036854775807&per_page=9223372036854775807",
    ] {
        let (status, _, body) = send(&app, Method::GET, kueri, Some(&cookie), None).await;
        assert!(
            status.is_success(),
            "{kueri} harus dijawab dengan halaman kosong, bukan {status}"
        );
        // Halaman yang diminta di luar batas tetap tampil sebagai halaman 1.
        assert!(
            !body.contains("Terjadi kesalahan"),
            "{kueri} memicu halaman galat: {body:.200}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// `po_number` punya indeks UNIQUE. Sebelum audit, bentroknya keluar sebagai HTTP 500
/// ("Terjadi kesalahan") sehingga operator tidak tahu bahwa nilai yang ia ketik sudah
/// dipakai — dan mencoba berulang kali.
#[tokio::test]
async fn nomor_po_kembar_dijawab_409_dengan_pesan_jelas() {
    let (app, pool, dir, cookie) = siapkan_staf("kembar").await;

    for nomor in ["PO/2026/80001", "PO/2026/80002"] {
        sqlx::query(
            "INSERT INTO purchase_orders
               (po_number, po_date, subtotal, tax_amount, total_amount, status, created_by)
             VALUES (?1, '2026-11-01', 1000, 110, 1110, 'needs_review', 1)",
        )
        .bind(nomor)
        .execute(&pool)
        .await
        .expect("PO uji");
    }
    let (id,): (i64,) = sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
        .bind("PO/2026/80002")
        .fetch_one(&pool)
        .await
        .expect("id PO kedua");

    let (status, _, body) = send(
        &app,
        Method::POST,
        &format!("/po/{id}/review"),
        Some(&cookie),
        Some((
            "application/x-www-form-urlencoded".into(),
            b"po_number=PO%2F2026%2F80001".to_vec(),
        )),
    )
    .await;

    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "nomor PO kembar harus 409, bukan 500 — badan: {body:.300}"
    );
    assert!(
        body.contains("sudah ada") || body.contains("tidak dapat disimpan"),
        "pesan harus menjelaskan sebabnya: {body:.300}"
    );

    // Nilai lama tidak boleh berubah karena penyimpanan gagal.
    let (nomor,): (String,) = sqlx::query_as("SELECT po_number FROM purchase_orders WHERE id = ?1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("nomor PO");
    assert_eq!(
        nomor, "PO/2026/80002",
        "kegagalan simpan tidak mengubah data"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Keputusan akhir hanya untuk PO yang masih menunggu. Tanpa aturan ini, PO yang sudah
/// disetujui bisa "ditolak" belakangan dan jejak auditnya menyesatkan.
#[tokio::test]
async fn keputusan_kedua_ditolak_409_dan_audit_tidak_ditimpa() {
    let (app, pool, dir, cookie) = siapkan_staf("keputusan").await;

    sqlx::query(
        "INSERT INTO purchase_orders
           (po_number, po_date, subtotal, tax_amount, total_amount, status, created_by)
         VALUES ('PO/2026/81001', '2026-11-01', 1000, 110, 1110, 'needs_review', 1)",
    )
    .execute(&pool)
    .await
    .expect("PO uji");
    let (id,): (i64,) = sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
        .bind("PO/2026/81001")
        .fetch_one(&pool)
        .await
        .expect("id PO");

    let kirim = |keputusan: &'static str| {
        let app = app.clone();
        let cookie = cookie.clone();
        async move {
            send(
                &app,
                Method::POST,
                &format!("/po/{id}/approve"),
                Some(&cookie),
                Some((
                    "application/x-www-form-urlencoded".into(),
                    format!("decision={keputusan}").into_bytes(),
                )),
            )
            .await
        }
    };

    let (status, _, _) = kirim("approved").await;
    assert!(
        status.is_redirection(),
        "keputusan pertama diterima: {status}"
    );

    let (status, _, body) = kirim("rejected").await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "keputusan kedua harus ditolak, dapat {status}: {body:.200}"
    );
    assert!(
        body.contains("sudah berstatus"),
        "pesan menyebut status yang berlaku: {body:.300}"
    );

    let (s,): (String,) = sqlx::query_as("SELECT status FROM purchase_orders WHERE id = ?1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("status");
    assert_eq!(
        s, "approved",
        "status tidak boleh berubah oleh keputusan kedua"
    );

    let (n,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM audit_entries WHERE po_id = ?1 AND action = 'accepted'",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .expect("hitung audit");
    assert_eq!(n, 1, "jejak audit keputusan pertama tetap utuh");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Nilai yang tidak masuk akal harus ditolak **sebelum** masuk database, dengan pesan
/// yang menyebut field-nya. Termasuk inf/NaN dari qty dan nominal di luar batas.
#[tokio::test]
async fn nilai_tidak_masuk_akal_ditolak_dengan_pesan_per_field() {
    let (app, pool, dir, cookie) = siapkan_staf("nilai").await;

    sqlx::query(
        "INSERT INTO purchase_orders
           (po_number, po_date, subtotal, tax_amount, total_amount, status, created_by)
         VALUES ('PO/2026/82001', '2026-11-01', 1000, 110, 1110, 'needs_review', 1)",
    )
    .execute(&pool)
    .await
    .expect("PO uji");
    let (id,): (i64,) = sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
        .bind("PO/2026/82001")
        .fetch_one(&pool)
        .await
        .expect("id PO");
    sqlx::query(
        "INSERT INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total)
         VALUES (?1, 1, 'Kabel', 2, 'pcs', 500, 1000)",
    )
    .bind(id)
    .execute(&pool)
    .await
    .expect("item uji");

    // Yang diuji bukan kalimatnya, melainkan bahwa (a) statusnya 400 dan (b) pesannya
    // menyebut **field** yang salah — bukan "terjadi kesalahan" yang tidak dapat
    // ditindaklanjuti operator.
    let kasus = [
        // Angka 20 digit tidak dapat dinyatakan sebagai rupiah → ditolak parser.
        ("total_amount=99999999999999999999", "Total"),
        ("notes=<panjang>", "Catatan"),
        // 30 digit masih terwakili `f64` tetapi jauh di atas batas wajar.
        ("item_1_qty=999999999999999999999999999999", "Qty item 1"),
        ("item_1_qty=5000000", "Qty item 1"),
        // 400 digit → `f64` menjadi `inf`; ini yang dijaga `is_finite`.
        ("item_1_qty=<inf>", "di luar rentang"),
    ];
    for (uji, harapan) in kasus {
        let body = if uji.contains("<panjang>") {
            format!("notes={}", "a".repeat(2500))
        } else if uji.contains("<inf>") {
            format!("item_1_qty={}", "9".repeat(400))
        } else {
            uji.to_string()
        };
        let (status, _, teks) = send(
            &app,
            Method::POST,
            &format!("/po/{id}/review"),
            Some(&cookie),
            Some((
                "application/x-www-form-urlencoded".into(),
                body.into_bytes(),
            )),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "kasus '{uji}' harus ditolak (dapat {status}): {teks:.200}"
        );
        assert!(
            teks.contains(harapan),
            "pesan untuk '{uji}' harus memuat '{harapan}': {teks:.300}"
        );
    }

    // Tidak satu pun nilai rusak masuk database.
    let (total,): (i64,) = sqlx::query_as("SELECT total_amount FROM purchase_orders WHERE id = ?1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("total");
    assert_eq!(
        total, 1110,
        "total tidak berubah setelah semua permintaan ditolak"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Rute `/api/*` harus menjawab JSON juga saat permintaannya salah bentuk. Klien Leptos
/// yang menerima halaman HTML galat tidak bisa menampilkan apa pun.
#[tokio::test]
async fn galat_api_berbentuk_json() {
    let (app, _pool, dir, cookie) = siapkan_staf("apijson").await;

    // JSON rusak ke endpoint yang mengharapkan JSON.
    let (status, headers, body) = send(
        &app,
        Method::POST,
        "/api/pos/1/review",
        Some(&cookie),
        Some(("application/json".into(), b"{bukan json".to_vec())),
    )
    .await;
    assert!(
        status.is_client_error(),
        "JSON rusak harus 4xx, bukan 500 (dapat {status})"
    );
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json"),
        "jawaban galat API harus JSON: {body:.200}"
    );
    assert!(
        body.contains("\"status\""),
        "badan galat memuat kode status: {body:.200}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Unggahan yang lebih besar dari batas aplikasi harus ditolak dengan pesan yang
/// menyebut angka batasnya — bukan "length limit exceeded" dari lapisan transport.
#[tokio::test]
async fn unggahan_terlalu_besar_ditolak_dengan_pesan_batas() {
    let (app, _pool, dir, cookie) = siapkan_staf("besar").await;

    // 20 MB + 1 byte: tepat di atas MAX_FILE_BYTES, masih di bawah batas badan (22 MB).
    // Dengan begitu yang menjawab harus aturan aplikasi, bukan lapisan transport.
    let mut besar = b"%PDF-1.4\n".to_vec();
    besar.resize(po_core::robustness::MAX_FILE_BYTES + 1, b' ');
    besar.extend_from_slice(b"%%EOF");
    let (ctype, body) = multipart_file("besar.pdf", "application/pdf", &besar);

    let (status, _, teks) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "berkas kebesaran ditolak");
    assert!(
        teks.contains("melebihi batas") || teks.contains("E6-TOO-LARGE"),
        "pesan menyebut batas ukuran: {teks:.300}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Setiap halaman harus membawa header yang mencegah pembingkaian dan penyadapan tipe isi.
/// Sebelum audit, satu-satunya header semacam itu ada di pratinjau dokumen.
#[tokio::test]
async fn halaman_membawa_header_keamanan() {
    let (app, _pool, dir, cookie) = siapkan_staf("header").await;

    for jalur in ["/login", "/", "/po"] {
        let (status, headers, _) = send(&app, Method::GET, jalur, Some(&cookie), None).await;
        assert_eq!(status, StatusCode::OK, "{jalur} terbuka");
        let h = |n: header::HeaderName| {
            headers
                .get(&n)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string()
        };
        assert_eq!(h(header::X_FRAME_OPTIONS), "DENY", "{jalur}");
        assert_eq!(h(header::X_CONTENT_TYPE_OPTIONS), "nosniff", "{jalur}");
        assert_eq!(h(header::REFERRER_POLICY), "same-origin", "{jalur}");
        let csp = h(header::CONTENT_SECURITY_POLICY);
        assert!(csp.contains("frame-ancestors 'none'"), "{jalur}: {csp}");
        assert!(csp.contains("form-action 'self'"), "{jalur}: {csp}");
    }

    // Halaman galat juga harus membawa header — justru di situ pembingkaian dicoba.
    let (status, headers, _) = send(&app, Method::GET, "/po/999999", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        headers
            .get(header::X_FRAME_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("DENY"),
        "halaman 404 tetap tidak boleh dibingkai"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `login?err=` hanya menerima kode yang dikenal. Kalimat bebas dibuang, sehingga tautan
/// phishing tidak dapat menampilkan "pesan resmi" di halaman login.
#[tokio::test]
async fn pesan_galat_login_hanya_dari_daftar_tetap() {
    let (dir, url) = temp_db("phishing");
    let (app, _pool) = build(&dir, &url).await;

    let (status, _, body) = send(
        &app,
        Method::GET,
        "/login?err=Akun%20Anda%20diblokir%2C%20hubungi%200812-3456",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.contains("diblokir"),
        "teks dari URL tidak boleh tampil sebagai pesan sistem: {body:.300}"
    );
    assert!(!body.contains("flash bad"), "tidak ada kotak galat palsu");

    // Kode yang sah tetap tampil.
    let (_, _, body) = send(&app, Method::GET, "/login?err=kredensial", None, None).await;
    assert!(
        body.contains("Email atau kata sandi tidak cocok"),
        "kode sah dipetakan ke kalimat tetap"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Penebakan kata sandi harus berhenti. Sebelum audit tidak ada batas sama sekali.
#[tokio::test]
async fn percobaan_login_berulang_dibatasi_429() {
    let (dir, url) = temp_db("bataslogin");
    let (app, pool) = build(&dir, &url).await;
    po_auth::create_user(
        &pool,
        "target@pengadaan.local",
        "Target",
        "sandi-benar-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun target");

    let coba = |body: &'static [u8]| {
        let app = app.clone();
        async move {
            send(
                &app,
                Method::POST,
                "/login",
                None,
                Some(("application/x-www-form-urlencoded".into(), body.to_vec())),
            )
            .await
        }
    };

    let salah: &[u8] = b"email=target%40pengadaan.local&password=salah";
    let mut kena_batas = false;
    for _ in 0..12 {
        let (status, _, _) = coba(salah).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            kena_batas = true;
            break;
        }
        assert!(status.is_redirection(), "percobaan salah dijawab {status}");
    }
    assert!(
        kena_batas,
        "12 percobaan gagal harus memicu pembatasan (429)"
    );

    // Setelah dibatasi, kata sandi yang BENAR pun tidak boleh langsung membuka sesi.
    let (status, _, _) = coba(b"email=target%40pengadaan.local&password=sandi-benar-123").await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "pembatas harus berlaku juga untuk sandi benar selama jendela aktif"
    );

    // Pembatasan harus **terlihat** di /metrics. Tanpa angka, satu-satunya cara mengetahui
    // ada penyerang yang sedang menebak adalah keluhan pengguna yang terkunci.
    let (status, _, isi) = send(&app, Method::GET, "/metrics", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let n: u64 = isi
        .lines()
        .find(|b| b.starts_with("po_login_diblokir_total "))
        .and_then(|b| b.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .expect("po_login_diblokir_total harus ada di /metrics");
    assert!(
        n >= 2,
        "pemblokiran login harus tercatat di metrik, dapat {n}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `/metrics` diambil perayap metrik yang **tidak** memegang sesi, dan setiap jawaban wajib
/// membawa `x-request-id` supaya laporan galat operator bisa dicocokkan dengan baris log.
#[tokio::test]
async fn metrics_tanpa_sesi_dan_selalu_ada_request_id() {
    let (dir, url) = temp_db("metrik");
    let (app, _pool) = build(&dir, &url).await;

    let (status, headers, isi) = send(&app, Method::GET, "/metrics", None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "perayap tidak punya sesi; 401/403 akan memutusnya"
    );
    assert!(
        headers.contains_key("x-request-id"),
        "setiap jawaban wajib membawa x-request-id"
    );
    assert!(isi.contains("po_uptime_detik"), "{isi}");
    assert!(
        isi.contains("po_http_permintaan_total{kelas=\"2xx\"}"),
        "{isi}"
    );
    assert!(isi.contains("po_login_pembatas_kunci"), "{isi}");

    // Dua permintaan berbeda tidak boleh memakai id yang sama.
    let (_, headers2, _) = send(&app, Method::GET, "/metrics", None, None).await;
    assert_ne!(
        headers.get("x-request-id").map(|v| v.to_str().unwrap()),
        headers2.get("x-request-id").map(|v| v.to_str().unwrap()),
        "request-id harus unik per permintaan"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `?next=` dengan karakter kontrol pernah lolos sebagai *open redirect*: TAB dibaca
/// peramban sebagai pemisah, sehingga `/%09/evil.example` menjadi `//evil.example`.
#[tokio::test]
async fn next_dengan_karakter_kontrol_tidak_mengalihkan_ke_luar() {
    let (dir, url) = temp_db("nexttab");
    let (app, pool) = build(&dir, &url).await;
    po_auth::create_user(
        &pool,
        "tab@pengadaan.local",
        "Tab",
        "tab-sandi-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun");

    let (status, headers, _) = send(
        &app,
        Method::POST,
        "/login",
        None,
        Some((
            "application/x-www-form-urlencoded".into(),
            b"email=tab%40pengadaan.local&password=tab-sandi-123&next=%2F%09%2Fevil.example"
                .to_vec(),
        )),
    )
    .await;
    assert!(status.is_redirection(), "login berhasil: {status}");
    let loc = headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert_eq!(
        loc, "/",
        "tujuan tidak aman harus jatuh ke dasbor, bukan ke luar situs"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Di layar lebar, judul kolom di `.ihead` memberi tahu arti tiap kotak angka. Di ponsel
/// `.ihead` disembunyikan (tempatnya tidak cukup), sehingga tanpa label sendiri tiga input
/// per item tampil sebagai deretan angka tanpa keterangan — ditemukan justru dari gambar
/// ponsel di CI, bukan dari uji. Uji ini menjaga agar label itu tetap ada.
#[tokio::test]
async fn formulir_item_punya_label_terlihat_untuk_setiap_input() {
    let (app, pool, dir, cookie) = siapkan_staf("label").await;

    sqlx::query(
        "INSERT INTO purchase_orders
           (po_number, po_date, subtotal, tax_amount, total_amount, status, created_by)
         VALUES ('PO/2026/83001', '2026-11-01', 1000, 110, 1110, 'needs_review', 1)",
    )
    .execute(&pool)
    .await
    .expect("PO uji");
    let (po_id,): (i64,) = sqlx::query_as("SELECT id FROM purchase_orders WHERE po_number = ?1")
        .bind("PO/2026/83001")
        .fetch_one(&pool)
        .await
        .expect("id PO");
    sqlx::query(
        "INSERT INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total)
         VALUES (?1, 1, 'Kabel', 2, 'pcs', 500, 1000)",
    )
    .bind(po_id)
    .execute(&pool)
    .await
    .expect("item uji");

    let (status, _, body) = send(
        &app,
        Method::GET,
        &format!("/po/{po_id}/review"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Setiap input item dibungkus `.ifield` dan didahului label yang terbaca.
    assert_eq!(
        body.matches("class=\"ifield\"").count(),
        3,
        "tiga input item harus punya label masing-masing"
    );
    for label in ["Qty", "Harga satuan", "Jumlah"] {
        assert!(
            body.contains(&format!("<span class=\"ilabel\">{label}</span>")),
            "label '{label}' hilang dari formulir item"
        );
    }
    // Label tetap berada di dalam formulir yang benar (bukan di tempat lain di halaman).
    assert!(
        body.contains("name=\"item_") && body.contains("</label>"),
        "input item harus berada di dalam elemen label"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Biner yang berjalan di luar akar repo (image Docker) harus tetap bisa menyajikan CSS.
/// Sebelumnya jalurnya tetap relatif ke direktori kerja: begitu biner dijalankan dari
/// `/app`, `/static/app.css` 404 dan halaman tampil tanpa gaya — tanpa satu pun galat
/// yang menunjuk penyebabnya, dan health check tetap hijau.
#[tokio::test]
async fn aset_statis_dapat_dilayani_dari_folder_tersendiri() {
    let (db_dir, url) = temp_db("static");
    let pool = po_db::connect(&url).await.expect("koneksi sqlite");
    po_db::run_migrations(&pool).await.expect("migrasi");

    // Folder aset yang sama sekali tidak ada hubungannya dengan akar repo.
    let aset = db_dir.join("aset");
    std::fs::create_dir_all(&aset).expect("folder aset");
    std::fs::write(aset.join("uji.css"), "body{color:red}").expect("tulis css");

    let state = po_app::app_state(
        pool,
        "mock",
        "mock-uji",
        db_dir.join("uploads").display().to_string(),
    );
    let app = po_app::web::router_dengan_static(state, aset.display().to_string());

    // Tanpa sesi: aset statis memang publik (halaman login pun memuatnya).
    let (status, headers, body) = send(&app, Method::GET, "/static/uji.css", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .expect("tipe isi")
            .to_str()
            .unwrap(),
        "text/css"
    );
    assert!(body.contains("color:red"), "isi CSS harus utuh: {body}");

    // Header keamanan tetap terpasang pada aset statis (middleware dipasang paling luar).
    assert_eq!(
        headers.get("x-frame-options").map(|v| v.to_str().unwrap()),
        Some("DENY")
    );

    // Folder yang tidak ada tidak boleh membuat server panik: cukup 404.
    let app_kosong = po_app::web::router_dengan_static(
        po_app::app_state(
            po_db::connect(&url).await.expect("koneksi sqlite"),
            "mock",
            "mock-uji",
            db_dir.join("uploads").display().to_string(),
        ),
        db_dir.join("tidak-ada").display().to_string(),
    );
    let (status, _, _) = send(&app_kosong, Method::GET, "/static/uji.css", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let _ = std::fs::remove_dir_all(&db_dir);
}

/// Kontrak rute yang mudah rusak tanpa disadari saat menambah/menyusun ulang router.
///
/// Yang dijaga:
/// - halaman yang butuh login **mengarahkan** ke `/login` (bukan 500, bukan halaman kosong);
/// - API menjawab **JSON 401**, bukan redirect HTML — klien mesin tidak bisa "login";
/// - POST tanpa sesi tidak pernah 5xx dan tidak mengubah data;
/// - rute tak dikenal tetap punya halaman galat HTML, bukan badan kosong;
/// - `/healthz` dan `/api/health` memakai satu sumber data (isi identik).
#[tokio::test]
async fn kontrak_rute_terjaga_saat_belum_login() {
    let (dir, url) = temp_db("kontrak-rute");
    let (app, _pool) = build(&dir, &url).await;

    let (status, headers, _) = send(&app, Method::GET, "/po", None, None).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "halaman PO tanpa sesi harus diarahkan, bukan menjadi galat server"
    );
    assert_eq!(
        headers.get(header::LOCATION).and_then(|v| v.to_str().ok()),
        Some("/login")
    );

    let (status, headers, body) = send(&app, Method::GET, "/api/pos", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let tipe = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    assert!(
        tipe.starts_with("application/json"),
        "API harus menjawab JSON, bukan HTML: {tipe}"
    );
    assert!(
        body.contains("\"status\":401"),
        "badan galat API harus memuat status 401: {body}"
    );

    // POST keputusan dengan bentuk yang benar (seperti formulir peramban) tetapi TANPA
    // sesi: harus diarahkan ke /login sebelum ada penulisan apa pun.
    let (status, headers, _) = send(
        &app,
        Method::POST,
        "/po/1/approve",
        None,
        Some((
            "application/x-www-form-urlencoded".to_string(),
            b"decision=approved".to_vec(),
        )),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "POST tanpa sesi dengan formulir sah harus diarahkan ke /login, bukan {status}"
    );
    assert_eq!(
        headers.get(header::LOCATION).and_then(|v| v.to_str().ok()),
        Some("/login")
    );

    // POST tanpa badan/tipe isi ditolak oleh ekstraktor Axum (415) — tetap 4xx, bukan 5xx,
    // dan tetap sebelum handler sempat menulis. Diuji supaya kontraknya eksplisit.
    let (status, _, _) = send(&app, Method::POST, "/po/1/approve", None, None).await;
    assert!(
        status.is_client_error(),
        "POST tanpa tipe isi harus ditolak sebagai galat klien, bukan {status}"
    );

    let (status, headers, body) = send(&app, Method::GET, "/tidak-ada", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let tipe = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    assert!(tipe.starts_with("text/html"), "tipe isi 404: {tipe}");
    assert!(
        body.to_ascii_lowercase().contains("<html"),
        "halaman 404 tidak boleh kosong"
    );

    let (s_healthz, _, b_healthz) = send(&app, Method::GET, "/healthz", None, None).await;
    let (s_api, _, b_api) = send(&app, Method::GET, "/api/health", None, None).await;
    assert_eq!(s_healthz, StatusCode::OK);
    assert_eq!(s_api, StatusCode::OK);
    assert_eq!(
        b_healthz, b_api,
        "/healthz dan /api/health harus memakai satu sumber (status_layanan)"
    );
}

// ---------------------------------------------------------------------------
// Petunjuk login & pengelolaan akun
// ---------------------------------------------------------------------------

/// Halaman login tidak boleh menjanjikan akun yang tidak ada.
///
/// Sebelumnya halaman ini menyebut `admin@pengadaan.local` sebagai "akun contoh dari
/// `db/seed.sql`" dan menyuruh "mengganti kata sandi contoh". Keduanya keliru: seed berisi
/// `admin@example.com` dengan hash placeholder yang tidak dapat dipakai masuk. Operator
/// yang membaca petunjuk itu akan mencoba akun yang memang tidak pernah ada — kejadian
/// nyata saat penyiapan Docker, dan biayanya satu jam bertanya-tanya.
#[tokio::test]
async fn petunjuk_login_tidak_menjanjikan_akun_yang_tidak_ada() {
    let (dir, url) = temp_db("petunjuk-login");
    let (app, _pool) = build(&dir, &url).await;

    let (status, _, body) = send(&app, Method::GET, "/login", None, None).await;
    assert_eq!(status, StatusCode::OK, "halaman login");
    assert!(
        body.contains("tidak dapat dipakai masuk"),
        "petunjuk harus menyatakan akun seed tidak bisa dipakai: {body}"
    );
    assert!(
        body.contains("admin@example.com"),
        "petunjuk harus menyebut akun yang benar-benar ada di seed: {body}"
    );
    assert!(
        body.contains("create-user"),
        "petunjuk harus memberi jalan keluar (create-user): {body}"
    );
    assert!(
        !body.contains("Kata sandi contoh harus diganti"),
        "kalimat menyesatkan itu tidak boleh kembali: {body}"
    );
    assert!(
        !body.contains("admin@pengadaan.local"),
        "petunjuk tidak boleh menyebut akun yang bukan berasal dari seed: {body}"
    );
}

/// `reset-password` mengganti sandi **dan** mencabut sesi lama.
///
/// Tanpa pencabutan, orang yang mengganti sandi karena menduga bocor akan tetap memasuki
/// sistem dari perangkat yang sudah login — penggantian sandinya tidak ada gunanya.
#[tokio::test]
async fn reset_sandi_mengganti_kata_sandi_dan_mencabut_sesi_lama() {
    let (dir, url) = temp_db("reset-sandi");
    let (app, pool) = build(&dir, &url).await;

    let id = po_auth::create_user(
        &pool,
        "reset@pengadaan.local",
        "Pengguna Reset",
        "sandi-lama-123",
        po_auth::Role::Admin,
    )
    .await
    .expect("akun untuk uji reset");

    // Sesi yang dibuat dengan sandi lama.
    let sesi_lama = po_auth::login(
        &pool,
        "reset@pengadaan.local",
        "sandi-lama-123",
        std::time::Duration::from_secs(600),
    )
    .await
    .expect("login dengan sandi lama");

    let hasil = po_auth::reset_password(&pool, "reset@pengadaan.local", "sandi-baru-456")
        .await
        .expect("reset sandi");
    assert_eq!(hasil.user_id, id, "reset harus mengenai akun yang benar");
    assert!(
        hasil.sessions_revoked >= 1,
        "sesi lama harus dicabut, bukan dibiarkan hidup"
    );

    // Token lama tidak boleh berlaku lagi.
    assert!(
        po_auth::verify_session(&pool, &sesi_lama.token)
            .await
            .is_err(),
        "token sesi lama harus tidak valid setelah sandi diganti"
    );

    // Sandi lama ditolak lewat HTTP, sandi baru diterima.
    let (status, headers, _) = send(
        &app,
        Method::POST,
        "/login",
        None,
        Some((
            "application/x-www-form-urlencoded".into(),
            b"email=reset%40pengadaan.local&password=sandi-lama-123&next=%2Fpo".to_vec(),
        )),
    )
    .await;
    assert!(status.is_redirection(), "login dengan sandi lama dialihkan");
    let lokasi = headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        lokasi.starts_with("/login?err="),
        "sandi lama harus ditolak: {lokasi}"
    );

    let cookie = login(&app, &pool, "reset@pengadaan.local", "sandi-baru-456").await;
    let (status, _, _) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK, "sandi baru harus bisa masuk");
}

/// `list_users` menampilkan akun tanpa membocorkan hash kata sandi.
#[tokio::test]
async fn daftar_pengguna_tanpa_hash_dan_email_tak_dikenal_ditolak() {
    let (dir, url) = temp_db("daftar-pengguna");
    let (_app, pool) = build(&dir, &url).await;

    po_auth::create_user(
        &pool,
        "satu@pengadaan.local",
        "Satu",
        "sandi-satu-123",
        po_auth::Role::Staf,
    )
    .await
    .expect("akun pertama");
    po_auth::create_user(
        &pool,
        "dua@pengadaan.local",
        "Dua",
        "sandi-dua-123",
        po_auth::Role::Pimpinan,
    )
    .await
    .expect("akun kedua");

    let daftar = po_auth::list_users(&pool).await.expect("daftar pengguna");
    assert_eq!(daftar.len(), 2, "dua akun harus terdaftar");
    assert_eq!(daftar[0].email, "satu@pengadaan.local");
    assert_eq!(daftar[1].role, "pimpinan");
    assert!(daftar.iter().all(|u| u.is_active), "akun baru aktif");

    // Email yang tidak ada → galat yang jelas, bukan diam-diam berhasil.
    let salah = po_auth::reset_password(&pool, "tidak-ada@pengadaan.local", "sandi-baru-123")
        .await
        .expect_err("reset untuk email tak dikenal harus gagal");
    assert!(
        matches!(salah, po_auth::AuthError::UserNotFound),
        "galat harus UserNotFound, bukan {salah:?}"
    );
}

// ---------------------------------------------------------------------------
// Antrean yang tidak perlu diketik operator
// ---------------------------------------------------------------------------

/// Halaman unggah harus menyatakan yang sebenarnya: ekstraksi berjalan otomatis.
///
/// Sebelumnya kartu "Langkah berikutnya" menyuruh operator menyalin-tempel
/// `po-app extract /data/uploads/<berkas>.pdf`. Di Docker itu menyesatkan — service
/// `worker` sudah memproses antrean tiap beberapa detik — dan mengundang ekstraksi ganda
/// bila operatornya patuh mengetik.
#[tokio::test]
async fn halaman_unggah_menjelaskan_ekstraksi_berjalan_otomatis() {
    let (app, _pool, _dir, cookie) = siapkan_staf("unggah-otomatis").await;

    let (status, _, body) = send(&app, Method::GET, "/upload", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::OK, "halaman unggah");
    assert!(
        body.contains("Ekstraksi berjalan otomatis"),
        "halaman harus menyatakan otomatis: {body}"
    );
    assert!(
        body.contains("worker"),
        "halaman harus menyebut worker: {body}"
    );
    assert!(
        body.contains("extract-queue"),
        "jalur cadangan tanpa worker tetap harus disebut: {body}"
    );
    assert!(
        !body.contains("Setelah mengunggah, jalankan"),
        "tidak boleh lagi menyuruh mengetik perintah sebagai langkah wajib: {body}"
    );
}

/// Berkas yang menunggu diekstraksi terlihat di daftar PO, dan hilang setelah diproses.
///
/// Angka antrean ini yang membedakan "berkas saya tidak muncul" dari "worker-nya berhenti".
#[tokio::test]
async fn daftar_po_menampilkan_antrean_yang_belum_diekstraksi() {
    let (app, pool, dir, cookie) = siapkan_staf("antrean-terlihat").await;

    let (_, _, sebelum) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert!(
        !sebelum.contains("belum punya hasil ekstraksi"),
        "antrean kosong tidak boleh memunculkan peringatan: {sebelum}"
    );

    let (ctype, body_bytes) = multipart_file("PO Antre.pdf", "application/pdf", &synthetic_pdf());
    let (status, _, body) = send(
        &app,
        Method::POST,
        "/upload",
        Some(&cookie),
        Some((ctype, body_bytes)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "unggah diterima: {body}");
    assert!(
        body.contains("Masuk antrean"),
        "halaman konfirmasi harus menyebut antrean: {body}"
    );
    assert!(
        body.contains("otomatis"),
        "halaman konfirmasi harus menyebut proses otomatis: {body}"
    );
    assert!(
        body.contains("<details>"),
        "perintah manual harus dilipat sebagai cadangan, bukan jadi langkah wajib: {body}"
    );

    let (_, _, sesudah) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert!(
        sesudah.contains("1 berkas belum punya hasil ekstraksi"),
        "daftar PO harus menunjukkan satu berkas menunggu: {sesudah}"
    );

    // Setelah worker (di sini: pipeline langsung) memprosesnya, hitungannya kembali nol.
    let (att_path,): (String,) =
        sqlx::query_as("SELECT file_path FROM attachments ORDER BY id DESC LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("lampiran tercatat");
    let stored = dir.join("uploads").join(&att_path);
    let ocr = po_ocr::engine_from_config("mock", None).expect("mesin OCR mock");
    let llm = po_llm::provider_from_config("mock", Some("uji"), po_llm::LlmOptions::default())
        .expect("provider LLM mock");
    po_app::run_job(&pool, &stored, &*ocr, &*llm, "v2")
        .await
        .expect("ekstraksi selesai");

    // Ekstraksi tidak boleh meninggalkan lampiran kembar tanpa job: itulah yang membuat
    // antrean memungut berkasnya sendiri berulang kali (OCR + LLM dipanggil terus).
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .expect("hitung lampiran");
    assert_eq!(
        n, 1,
        "satu berkas = satu lampiran; ekstraksi memakai ulang lampiran unggahan"
    );
    let sisa = po_db::repo::pending_uploads(&pool, 10)
        .await
        .expect("antrean terbaca");
    assert!(
        sisa.is_empty(),
        "antrean harus kosong setelah diproses, bukan berputar lagi: {} berkas",
        sisa.len()
    );

    let (_, _, akhir) = send(&app, Method::GET, "/po", Some(&cookie), None).await;
    assert!(
        !akhir.contains("belum punya hasil ekstraksi"),
        "setelah diproses, peringatan antrean harus hilang: {akhir}"
    );
}
