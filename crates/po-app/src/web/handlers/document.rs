//! Pratinjau dokumen PO (berkas PDF sementara untuk `<iframe>` halaman review).
//!
//! ## Mengapa lewat server, bukan `/static`
//!
//! Berkas unggahan berisi data pengadaan. Menyajikannya sebagai berkas statis berarti
//! siapa pun yang tahu URL-nya dapat mengunduhnya tanpa login. Endpoint ini memeriksa
//! sesi lebih dulu dan **tidak** menyentuh disk pengguna selain untuk membaca berkas
//! yang memang tercatat di tabel `attachments`.
//!
//! ## Alur
//!
//! ```text
//! job (attachment_id) → attachments.file_path → data/uploads/<sha>.<ext>
//!     ├─ JPEG  → rakit PDF satu halaman (pdf_merge)
//!     ├─ PNG   → jawab langsung sebagai image/png (peramban tampil di <img>)
//!     └─ PDF   → kirim apa adanya (sudah PDF)
//! ```
//!
//! Bila berkas sumber sudah tidak ada di disk (mis. dibersihkan), jawabannya `404`
//! dengan pesan yang jelas — bukan halaman galat 500.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};

use crate::pdf_merge::{build_single_page_jpeg, ImageKind};
use crate::web::auth_mw::CurrentUser;
use crate::web::handlers::{parse_id, WebError};
use crate::web::AppState;

/// Titik masuk: `GET /po/:id/document`.
pub async fn po_document(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
) -> Response {
    // Pratinjau memuat data keuangan: wajib login, walau hanya membaca.
    if sess.is_none() {
        return WebError::Unauthorized.into_response();
    }
    let po_id = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };

    let path = match source_file(&state, po_id).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            return WebError::NotFound(format!(
                "Dokumen sumber PO #{po_id} (belum ada berkas yang diekstraksi)"
            ))
            .into_response()
        }
        Err(e) => return e.into_response(),
    };

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            return WebError::NotFound(format!(
                "Berkas sumber PO #{po_id} tidak ditemukan di folder unggahan"
            ))
            .into_response()
        }
    };

    match ImageKind::sniff(&bytes) {
        Some(ImageKind::Jpeg) => match build_single_page_jpeg(&bytes) {
            Ok(pdf) => pdf_response(pdf, Disposition::Inline),
            Err(e) => {
                tracing::warn!(po_id, error = %e, "gagal merakit PDF pratinjau");
                WebError::Internal(e.to_string()).into_response()
            }
        },
        // PNG tidak dirangkai ulang: peramban menampilkannya langsung, dan setiap
        // konversi tambahan adalah kesempatan baru untuk merusak gambar.
        Some(ImageKind::Png) => {
            let mut resp = Response::new(Body::from(bytes));
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            resp.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("inline"),
            );
            resp.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            resp
        }
        None => {
            if bytes.starts_with(b"%PDF") {
                pdf_response(bytes, Disposition::Inline)
            } else {
                WebError::BadRequest(
                    "Berkas sumber bukan PDF/PNG/JPEG; pratinjau tidak tersedia".into(),
                )
                .into_response()
            }
        }
    }
}

/// Jawaban PDF dengan header yang aman.
///
/// `inline` untuk pratinjau di dalam halaman; `attachment` untuk unduhan arsip.
fn pdf_response(bytes: Vec<u8>, disposisi: Disposition) -> Response {
    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static(match disposisi {
            Disposition::Inline => "inline",
            Disposition::Attachment => "attachment",
        }),
    );
    // Jangan pernah membiarkan peramban menebak jenis isi: berkas berasal dari pengguna.
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Pratinjau tidak boleh di-cache publik (data pengadaan).
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=60"),
    );
    resp
}

/// Cara berkas dikirim ke peramban.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Inline,
    Attachment,
}

/// Cari berkas sumber PO lewat job ekstraksi terakhirnya.
///
/// `pub(crate)` karena halaman review memakainya untuk memutuskan apakah panel
/// pratinjau ditampilkan (lebih baik menjelaskan "belum ada dokumen" daripada
/// menampilkan halaman galat di dalam `<iframe>`).
pub(crate) async fn source_file(
    state: &AppState,
    po_id: i64,
) -> Result<Option<std::path::PathBuf>, WebError> {
    // Ambil `file_path` lampiran dari job terakhir yang menghasilkan PO ini.
    let row: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT a.file_path
           FROM extraction_jobs j
           JOIN attachments a ON a.id = j.attachment_id
          WHERE j.po_id = ?1
          ORDER BY j.id DESC
          LIMIT 1",
    )
    .bind(po_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| WebError::Internal(e.to_string()))?;

    let Some((Some(file_path),)) = row else {
        return Ok(None);
    };

    // `file_path` tersimpan relatif terhadap folder unggahan; tolak bila berisi
    // komponen jalur (pertahanan berlapis: nilai ini ditulis sistem, bukan pengguna).
    if file_path.contains("..") || file_path.starts_with('/') {
        tracing::warn!(po_id, %file_path, "file_path mencurigakan diabaikan");
        return Ok(None);
    }

    Ok(Some(std::path::Path::new(&state.uploads()).join(file_path)))
}

/// `GET /po/:id/document/download` — kirim sebagai unduhan (untuk arsip).
pub async fn po_document_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
) -> Response {
    if sess.is_none() {
        return WebError::Unauthorized.into_response();
    }
    let po_id = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    match source_file(&state, po_id).await {
        Ok(Some(path)) => match std::fs::read(&path) {
            Ok(bytes) => match ImageKind::sniff(&bytes) {
                Some(ImageKind::Jpeg) => match build_single_page_jpeg(&bytes) {
                    Ok(pdf) => pdf_response(pdf, Disposition::Attachment),
                    Err(e) => WebError::Internal(e.to_string()).into_response(),
                },
                _ => pdf_response(bytes, Disposition::Attachment),
            },
            Err(_) => WebError::NotFound(format!("berkas PO #{po_id}")).into_response(),
        },
        Ok(None) => WebError::NotFound(format!("dokumen PO #{po_id}")).into_response(),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jalur_relatif_ditolak_bila_mengandung_titik_dua() {
        // Pertahanan berlapis: walau nilai ditulis sistem, tetap diperiksa.
        for jahat in ["../../etc/passwd", "..\\windows\\win.ini", "/etc/shadow"] {
            let ditolak = jahat.contains("..") || jahat.starts_with('/');
            assert!(ditolak, "'{jahat}' harus ditolak");
        }
        for aman in ["abc123.pdf", "a1b2c3.png"] {
            let ditolak = aman.contains("..") || aman.starts_with('/');
            assert!(!ditolak, "'{aman}' harus diterima");
        }
    }

    #[test]
    fn disposisi_menentukan_header_yang_benar() {
        let inline = pdf_response(b"%PDF-1.4".to_vec(), Disposition::Inline);
        assert_eq!(
            inline.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "inline"
        );
        let unduh = pdf_response(b"%PDF-1.4".to_vec(), Disposition::Attachment);
        assert_eq!(
            unduh.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "attachment"
        );
        // Header keamanan selalu ada, apa pun cara pengirimannya.
        for r in [inline, unduh] {
            assert_eq!(
                r.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
                "nosniff"
            );
            assert!(r.headers().get(header::CACHE_CONTROL).is_some());
        }
    }
}
