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
    let addr: SocketAddr = bind_addr
        .parse()
        .with_context(|| format!("BIND_ADDR '{bind_addr}' bukan alamat yang valid (contoh 0.0.0.0:3000)"))?;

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

    // `into_make_service_with_connect_info` membuat alamat IP klien tersedia bagi handler.
    // Pembatas login membutuhkannya: tanpa IP, semua percobaan gagal dari mana pun
    // dihitung sebagai satu sumber (dan satu penyerang dapat mengunci pengguna lain).
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server berhenti dengan galat")?;

    println!("Server dihentikan.");
    Ok(())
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
