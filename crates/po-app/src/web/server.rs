//! Penjalan server: pengikatan alamat, log, dan penghentian yang rapi.
//!
//! Alamat bind dibaca dari `BIND_ADDR` (default `0.0.0.0:3000`).
//!
//! Mengapa `0.0.0.0` dan bukan `127.0.0.1`: agar server dapat dibuka dari peramban
//! di mesin lain pada jaringan yang sama, dan agar lingkungan pratinjau (container)
//! bisa meneruskan permintaan. Konsekuensinya server **mendengarkan** di semua antarmuka
//! lokal; untuk penyebaran nyata tetap perlu HTTPS + autentikasi yang kuat (BAB 6).

use std::net::SocketAddr;

use anyhow::{Context, Result};

use super::{router, AppState};

/// Jalankan server sampai menerima Ctrl+C.
pub async fn serve(state: AppState, bind_addr: &str) -> Result<()> {
    let addr = alamat_bind(bind_addr)?;

    let app = router(state);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("gagal mengikat {addr}"))?;
    let local = listener.local_addr().unwrap_or(addr);

    println!("Server berjalan di http://{local}");
    println!("  Masuk      : http://{local}/login");
    println!("  Daftar PO  : http://{local}/po");
    println!("  Kesehatan  : http://{local}/healthz");
    println!("Tekan Ctrl+C untuk berhenti.");

    sajikan(listener, app, shutdown_signal()).await?;

    println!("Server dihentikan.");
    Ok(())
}

/// Ubah `BIND_ADDR` menjadi alamat yang dapat diikat.
///
/// Dipisah supaya bentuk masukan yang salah bisa diuji tanpa membuka socket: pesan galatnya
/// satu-satunya petunjuk yang dimiliki operator yang salah tulis `.env`.
fn alamat_bind(bind_addr: &str) -> Result<SocketAddr> {
    bind_addr.parse().with_context(|| {
        format!("BIND_ADDR '{bind_addr}' bukan alamat yang valid (contoh 0.0.0.0:3000)")
    })
}

/// Layani permintaan sampai `mati` selesai (penghentian rapi).
///
/// Dipisah dari [`serve`] karena `serve` menunggu Ctrl+C/SIGTERM — sinyal yang tidak bisa
/// dikirim ke satu tugas di dalam proses uji tanpa mematikan seluruh proses uji. Tanpa
/// pemisahan ini, satu-satunya cara menguji jalur socket adalah menjalankan biner, dan itu
/// bukan lagi uji in-process. Uji `sajikan_melayani_lewat_socket_...` memakai pintu ini.
///
/// `into_make_service_with_connect_info` **wajib** ada di sini, bukan di pemanggil: tanpa
/// alamat IP peer, pembatas login jatuh ke penanda `"lokal"` dan memperlakukan semua klien
/// sebagai satu sumber — satu penyerang lalu mengunci seluruh kantor. Uji yang sama
/// membuktikan ekstraktor `ConnectInfo` benar-benar terisi.
async fn sajikan<F>(listener: tokio::net::TcpListener, app: axum::Router, mati: F) -> Result<()>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(mati)
    .await
    .context("server berhenti dengan galat")
}

/// Tunggu Ctrl+C (atau SIGTERM di Linux).
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::warn!(error = %e, "gagal memasang handler Ctrl+C");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(e) => tracing::warn!(error = %e, "gagal memasang handler SIGTERM"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    tracing::info!("sinyal berhenti diterima, menutup koneksi aktif");
}

#[cfg(test)]
mod tests {
    //! Uji untuk bagian `server.rs` yang tidak pernah tersentuh: penguraian `BIND_ADDR`,
    //! jalur socket sungguhan (`axum::serve` + `ConnectInfo`), dan penghentian rapi.
    //!
    //! Uji web lain memakai `tower::oneshot`, yang **tidak** membuka socket. Akibatnya tiga
    //! hal di berkas ini tidak pernah dijalankan siapa pun: pengikatan alamat, penyediaan
    //! `ConnectInfo`, dan `with_graceful_shutdown`. Ketiganya bisa rusak dengan uji tetap
    //! hijau — dan yang kedua diam-diam mematikan pembatas login per IP.

    use super::*;
    use std::time::Duration;

    #[test]
    fn alamat_bind_menolak_masukan_bukan_alamat() {
        let e = alamat_bind("bukan-alamat").expect_err("harus ditolak");
        let pesan = e.to_string();
        assert!(pesan.contains("bukan alamat yang valid"), "{pesan}");
        assert!(
            pesan.contains("bukan-alamat"),
            "pesan harus menyebut nilai yang salah: {pesan}"
        );
        assert!(
            pesan.contains("0.0.0.0:3000"),
            "pesan harus memberi contoh bentuk yang benar: {pesan}"
        );
    }

    #[test]
    fn alamat_bind_menerima_bentuk_wajar() {
        assert_eq!(alamat_bind("0.0.0.0:3000").expect("sah").port(), 3000);
        assert_eq!(
            alamat_bind("127.0.0.1:8080").expect("sah").ip().to_string(),
            "127.0.0.1"
        );
        // Port 0 = "pilih sendiri oleh OS"; sah dan dipakai uji untuk menghindari bentrok.
        assert!(alamat_bind("127.0.0.1:0").is_ok());
    }

    #[tokio::test]
    async fn sajikan_melayani_lewat_socket_dan_menyediakan_connect_info() {
        use axum::extract::ConnectInfo;
        use axum::routing::get;

        // Router sekecil mungkin: yang diuji adalah jalur server, bukan handler aplikasi.
        // Handler ini menjawab dengan IP peer — persis data yang dibutuhkan pembatas login.
        let app = axum::Router::new().route(
            "/ip",
            get(|ConnectInfo(addr): ConnectInfo<SocketAddr>| async move { addr.ip().to_string() }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port uji");
        let alamat = listener.local_addr().expect("alamat uji");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();

        let server = tokio::spawn(sajikan(listener, app, async move {
            let _ = rx.await;
        }));

        let jawab = get_http(alamat, "/ip").await;
        assert!(jawab.starts_with("HTTP/1.1 200"), "jawaban: {jawab}");
        assert!(
            jawab.contains("127.0.0.1"),
            "ConnectInfo harus berisi IP peer, bukan penanda 'lokal': {jawab}"
        );

        // Penghentian rapi: future `sajikan` selesai karena sinyal, bukan karena panic.
        tx.send(()).ok();
        tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("server harus berhenti setelah sinyal berhenti")
            .expect("tugas server tidak boleh panic")
            .expect("berhenti tanpa galat");

        // Setelah berhenti, port tidak lagi menerima koneksi. Diperiksa berulang karena
        // penutupan soket di kernel tidak selalu terjadi pada instruksi berikutnya.
        let mut ditutup = false;
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(alamat).await.is_err() {
                ditutup = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            ditutup,
            "port seharusnya berhenti menerima koneksi setelah penghentian rapi"
        );
    }

    /// Klien HTTP seadanya lewat socket sungguhan — tanpa menambah dependensi uji.
    async fn get_http(alamat: SocketAddr, jalur: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(alamat)
            .await
            .expect("sambung ke server uji");
        let permintaan = format!("GET {jalur} HTTP/1.1\r\nHost: uji\r\nConnection: close\r\n\r\n");
        s.write_all(permintaan.as_bytes()).await.expect("kirim");
        let mut buf = String::new();
        s.read_to_string(&mut buf).await.expect("baca jawaban");
        buf
    }
}
