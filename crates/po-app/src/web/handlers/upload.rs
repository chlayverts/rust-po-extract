//! Unggah dokumen PO.
//!
//! ## Keputusan desain: unggah **tidak** langsung mengekstraksi
//!
//! Ekstraksi (OCR + LLM) membutuhkan detik hingga puluhan detik. Menjalankannya di dalam
//! request HTTP membuat browser menunggu dan server menahan koneksi. Karena itu unggah
//! hanya **menyimpan berkas ke antrean**, lalu **worker** yang memprosesnya — di Docker,
//! service `worker` memeriksa antrean tiap 10 detik, sehingga operator tidak perlu
//! mengetik perintah apa pun. Halaman web karena itu menjelaskan bahwa ekstraksi berjalan
//! otomatis, dan hanya menyebut perintah manual sebagai jalur cadangan bagi server yang
//! dijalankan tanpa worker.
//!
//! ## Batas keamanan
//!
//! - nama berkas dari pengguna **tidak** dipakai sebagai jalur; nama disimpan sebagai
//!   metadata, sedangkan berkas disimpan dengan nama hash;
//! - hanya `.pdf`, `.png`, `.jpg`, `.jpeg` yang diterima;
//! - ukuran dibatasi (`MAX_BYTES`), karena `DefaultBodyLimit` Axum melindungi memori.

use std::collections::HashMap;

use axum::extract::{Multipart, State};
use axum::response::{Html, IntoResponse, Response};

use crate::web::auth_mw::{view_of, CurrentUser};
use crate::web::handlers::WebError;
use crate::web::templates::{esc, layout};
use crate::web::AppState;

/// Batas ukuran berkas. Nilainya **diambil dari `po_core::robustness`** agar aturan
/// yang sama dipakai halaman unggah, CLI `extract`, dan uji ketahanan E6 — bukan tiga
/// angka berbeda yang bisa saling menyimpang.
pub const MAX_BYTES: usize = po_core::robustness::MAX_FILE_BYTES;

const ALLOWED_EXT: [&str; 4] = ["pdf", "png", "jpg", "jpeg"];

pub async fn upload_form(
    State(state): State<AppState>,
    CurrentUser(sess): CurrentUser,
) -> Result<Html<String>, WebError> {
    let view = view_of(sess.as_ref());
    if !sess.as_ref().map(|s| s.role.can_write()).unwrap_or(false) {
        return Err(WebError::Forbidden);
    }

    let mut body = String::with_capacity(2048);
    body.push_str("<section class=\"pagehead\"><h1>Unggah dokumen PO</h1>");
    body.push_str("<p class=\"sub\">Berkas PDF, PNG, atau JPG. Setelah tersimpan, ekstraksi dijalankan lewat antrean.</p></section>");

    body.push_str("<section class=\"card\">");
    body.push_str("<form method=\"post\" action=\"/upload\" enctype=\"multipart/form-data\">");
    body.push_str("<div class=\"field\"><label for=\"file\">Berkas</label>");
    body.push_str("<input id=\"file\" name=\"file\" type=\"file\" accept=\".pdf,.png,.jpg,.jpeg\" required></div>");
    body.push_str("<div class=\"field\"><label for=\"note\">Catatan (opsional)</label>");
    body.push_str("<input id=\"note\" name=\"note\" type=\"text\" maxlength=\"200\" placeholder=\"mis. PO dari vendor A, batch September\"></div>");
    body.push_str("<button class=\"btn primary\" type=\"submit\">Unggah</button>");
    body.push_str("</form>");
    body.push_str(&format!(
        "<p class=\"hint\">Batas ukuran {} MB. Berkas disimpan dengan nama hash agar duplikat mudah dikenali.</p>",
        MAX_BYTES / (1024 * 1024)
    ));
    body.push_str("</section>");

    // Sebelumnya kartu ini menyuruh operator menyalin-tempel `po-app extract ...` seolah
    // itu langkah wajib. Di Docker, service `worker` sudah memproses antrean tiap beberapa
    // detik; menyuruh mengetik perintahnya hanya menimbulkan pekerjaan palsu (dan berkas
    // yang sama bisa diekstrak dua kali). Perintah manual tetap ada — sebagai jalur
    // cadangan untuk server yang dijalankan tanpa worker.
    body.push_str("<section class=\"card note\"><h2>Ekstraksi berjalan otomatis</h2>");
    body.push_str(
        "<p>Berkas yang diunggah masuk antrean dan diproses <strong>worker</strong> \
         (service <code>worker</code> di <code>docker compose</code>, memeriksa antrean \
         tiap 10 detik). Hasilnya muncul di \
         <a href=\"/po?status=needs_review\">daftar PO</a> berstatus \
         <em>perlu ditinjau</em>.</p>",
    );
    body.push_str(&format!(
        "<details><summary>Menjalankan tanpa worker \
         (mis. <code>cargo run -p po-app -- serve</code> di laptop)</summary>\
         <p class=\"sub\">Tanpa worker tidak ada yang memproses antrean. \
         Jalankan seluruh antrean:</p><pre><code>po-app extract-queue</code></pre>\
         <p class=\"sub\">atau satu berkas saja:</p><pre><code>{}</code></pre></details>",
        esc(&state.manual_extract_command())
    ));
    body.push_str("</section>");

    Ok(Html(layout("Unggah", view.as_ref(), "upload", &body)))
}

pub async fn upload_submit(
    State(state): State<AppState>,
    CurrentUser(sess): CurrentUser,
    mut multipart: Multipart,
) -> Result<Response, WebError> {
    let sess = sess.ok_or(WebError::Unauthorized)?;
    sess.require_write()?;

    let mut saved: Option<(String, i64, String)> = None; // (nama, ukuran, sha)
    let mut note = String::new();
    let mut field_seen = HashMap::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| WebError::BadRequest(format!("formulir tidak dapat dibaca: {e}")))?
    {
        let name = field.name().unwrap_or_default().to_string();

        if name == "note" {
            let text = field
                .text()
                .await
                .map_err(|e| WebError::BadRequest(format!("catatan tidak terbaca: {e}")))?;
            note = text.trim().chars().take(200).collect();
            continue;
        }

        if name != "file" {
            continue;
        }

        let file_name = field.file_name().unwrap_or_default().to_string();
        let ext = file_name
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default();
        if !ALLOWED_EXT.contains(&ext.as_str()) {
            return Err(WebError::BadRequest(format!(
                "jenis berkas '.{ext}' tidak didukung. Gunakan PDF, PNG, atau JPG."
            )));
        }

        let bytes = field
            .bytes()
            .await
            .map_err(|e| WebError::BadRequest(format!("berkas tidak terbaca: {e}")))?;

        // Pemeriksaan awal bersama (E6): berkas kosong, ukuran, jenis isi (dari sihir
        // berkas, bukan ekstensi), dan PDF terenkripsi.
        // Memakai fungsi yang sama dengan pipeline berarti pesan galat di web dan CLI
        // konsisten — dan aturan tidak bisa "lupa diperbarui" di salah satu tempat.
        match po_core::robustness::precheck_bytes(&file_name, &bytes) {
            po_core::robustness::Precheck::Accepted { notes, .. } => {
                for n in notes {
                    tracing::info!(file = %file_name, "{n}");
                }
            }
            po_core::robustness::Precheck::Rejected { code, message } => {
                return Err(WebError::BadRequest(format!("{message} ({code})")));
            }
        }

        let sha = crate::pipeline::sha256_hex(&bytes);
        let safe_name = sanitize_file_name(&file_name, &ext);
        let dir = state.uploads().to_string();
        std::fs::create_dir_all(&dir)
            .map_err(|e| WebError::Internal(format!("gagal membuat folder antrean: {e}")))?;

        // Nama simpan = hash + ekstensi → duplikat otomatis bertabrakan (bukan menimpa
        // berkas lain) dan tidak mungkin "keluar" dari folder.
        let stored = format!("{sha}.{ext}");
        let path = std::path::Path::new(&dir).join(&stored);
        // `create_new` (bukan `exists()` lalu `write`): dua unggahan bersamaan dengan
        // isi yang sama tidak boleh saling menimpa di tengah penulisan. Nama berkas
        // berasal dari SHA-256 isinya, jadi "sudah ada" berarti isinya identik dan
        // berkas lama boleh dipakai apa adanya.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(&bytes)
                    .map_err(|e| WebError::Internal(format!("gagal menyimpan berkas: {e}")))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(WebError::Internal(format!("gagal menyimpan berkas: {e}"))),
        }

        field_seen.insert("stored", stored.clone());
        saved = Some((safe_name, bytes.len() as i64, sha));
    }

    let Some((file_name, size, sha)) = saved else {
        return Err(WebError::BadRequest("tidak ada berkas yang dikirim".into()));
    };

    // Catat lampiran; `po_id` kosong karena PO belum ada (dibuat saat ekstraksi).
    //
    // Berkas disimpan dengan nama hash, jadi isi yang sama selalu menunjuk berkas fisik
    // yang sama. Baris `attachments` juga harus tunggal per hash: sebelumnya setiap
    // unggahan menambah baris baru, sehingga mengunggah ulang berkas yang sama membuat
    // antrean menampilkan dokumen yang sama berkali-kali dan pratinjau bisa menunjuk
    // salinan yang salah. Bila hash sudah ada, baris itu dipakai kembali; catatan baru
    // hanya diisi bila belum ada catatan sebelumnya.
    let stored = field_seen
        .get("stored")
        .cloned()
        .unwrap_or_else(|| "?".into());
    let mime = mime_for(&file_name);
    let existing: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM attachments WHERE sha256 = ?1 ORDER BY id ASC LIMIT 1")
            .bind(&sha)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| WebError::Internal(format!("gagal memeriksa lampiran: {e}")))?;

    let reused = if let Some((id,)) = existing {
        if !note.is_empty() {
            sqlx::query(
                "UPDATE attachments SET note = ?1 WHERE id = ?2 AND (note IS NULL OR note = '')",
            )
            .bind(&note)
            .bind(id)
            .execute(&state.db)
            .await
            .map_err(|e| WebError::Internal(format!("gagal menyimpan catatan: {e}")))?;
        }
        true
    } else {
        let catatan: Option<&str> = if note.is_empty() {
            None
        } else {
            Some(note.as_str())
        };
        sqlx::query(
            "INSERT INTO attachments (file_path, file_name, mime_type, size_bytes, sha256, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(&stored)
        .bind(&file_name)
        .bind(mime)
        .bind(size)
        .bind(&sha)
        .bind(catatan)
        .execute(&state.db)
        .await
        .map_err(|e| WebError::Internal(format!("gagal mencatat lampiran: {e}")))?;
        false
    };

    tracing::info!(
        user_id = sess.user_id,
        bytes = size,
        sha = %sha,
        "berkas PO diunggah"
    );

    let mut body = String::with_capacity(1024);
    body.push_str("<section class=\"card\"><h1>Berkas diterima</h1>");
    body.push_str(&format!(
        "<p>{} ({} KB) tersimpan di antrean.</p>",
        esc(&file_name),
        size / 1024
    ));
    body.push_str(&format!(
        "<p class=\"sub\">Sidik SHA-256: <code>{}</code></p>",
        esc(&sha)
    ));
    if !note.is_empty() {
        body.push_str(&format!("<p class=\"sub\">Catatan: {}</p>", esc(&note)));
    }
    body.push_str(
        "<p class=\"sub\">Masuk antrean — worker memprosesnya otomatis, \
         hasilnya muncul di <a href=\"/po\">daftar PO</a> sebagai \
         <em>perlu ditinjau</em>.</p>",
    );
    body.push_str(&format!(
        "<details><summary>Proses manual berkas ini</summary><pre><code>po-app extract {}/{}</code></pre></details>",
        esc(state.uploads()),
        esc(&stored)
    ));
    body.push_str("<p><a class=\"btn\" href=\"/po\">Lihat daftar PO</a> <a class=\"btn ghost\" href=\"/upload\">Unggah lagi</a></p>");
    if reused {
        // Jujur ke operator: berkas ini sudah pernah masuk antrean, jadi tidak muncul
        // dua kali di daftar. Isi berkas identik (SHA-256 sama), jadi tidak ada data
        // yang hilang.
        body.push_str(
            "<p class=\"sub\">Berkas dengan sidik yang sama sudah ada di antrean; \
             tidak dicatat dua kali.</p>",
        );
    }
    body.push_str("</section>");

    let view = view_of(Some(&sess));
    // 201 Created lebih tepat daripada 200: sumber daya baru terbentuk.
    Ok((
        axum::http::StatusCode::CREATED,
        Html(layout("Berkas diterima", view.as_ref(), "upload", &body)),
    )
        .into_response())
}

/// Bersihkan nama berkas untuk **ditampilkan** (bukan untuk jalur simpan).
///
/// Dua langkah, dan urutannya penting:
/// 1. buang seluruh komponen jalur — `../../etc/passwd` menjadi `passwd`;
/// 2. ganti setiap karakter di luar daftar putih dengan `_`.
///
/// Tanpa langkah 1, `../..` berubah menjadi rangkaian garis bawah dan nama berkas asli
/// hilang; tanpa langkah 2, nama seperti `x"onmouseover=` bisa merusak atribut HTML.
pub fn sanitize_file_name(raw: &str, ext: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let base = last.rsplit_once('.').map(|(b, _)| b).unwrap_or(last);
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | ' ' | '-' | '_' | '(' | ')' => c,
            _ => '_',
        })
        .take(80)
        .collect();
    let cleaned = cleaned.trim().to_string();
    let cleaned = if cleaned.is_empty() {
        "dokumen".to_string()
    } else {
        cleaned
    };
    format!("{cleaned}.{ext}")
}

fn mime_for(name: &str) -> &'static str {
    match name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .as_deref()
    {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nama_berkas_dibersihkan() {
        assert_eq!(
            sanitize_file_name("PO Vendor A.pdf", "pdf"),
            "PO Vendor A.pdf"
        );
        // Komponen jalur dibuang, bukan diubah menjadi garis bawah.
        assert_eq!(sanitize_file_name("../../etc/passwd", "png"), "passwd.png");
        assert_eq!(sanitize_file_name("<script>.pdf", "pdf"), "_script_.pdf");
    }

    #[test]
    fn nama_berkas_kosong_dapat_default() {
        assert_eq!(sanitize_file_name(".pdf", "pdf"), "dokumen.pdf");
        assert_eq!(sanitize_file_name("", "pdf"), "dokumen.pdf");
    }

    #[test]
    fn nama_berkas_tidak_bisa_memuat_jalur() {
        let s = sanitize_file_name("C:\\Windows\\system32\\x.pdf", "pdf");
        assert_eq!(s, "x.pdf", "hanya nama berkas terakhir yang dipakai");
        assert!(!s.contains('/'));
        assert!(!s.contains('\\'));
        assert!(!s.contains(':'));
    }

    #[test]
    fn nama_berkas_dibatasi_panjang() {
        let panjang = "a".repeat(300);
        let s = sanitize_file_name(&panjang, "pdf");
        assert!(s.len() <= 85, "nama harus dipotong, dapat {}", s.len());
    }

    #[test]
    fn berkas_kosong_dan_terlalu_besar_ditolak_lewat_precheck() {
        use po_core::robustness::{precheck_bytes, Precheck};
        assert!(matches!(
            precheck_bytes("a.pdf", b""),
            Precheck::Rejected { .. }
        ));
        let besar = vec![0u8; MAX_BYTES + 1];
        assert!(matches!(
            precheck_bytes("a.pdf", &besar),
            Precheck::Rejected { .. }
        ));
    }

    #[test]
    fn batas_ukuran_web_sama_dengan_aturan_bersama() {
        // Bila salah satu angka diubah, test ini gagal — mencegah aturan bercabang.
        assert_eq!(MAX_BYTES, po_core::robustness::MAX_FILE_BYTES);
    }

    #[test]
    fn pdf_terenkripsi_ditolak_sebelum_disimpan() {
        use po_core::robustness::precheck_bytes;
        let mut v = b"%PDF-1.7\n".to_vec();
        v.resize(50 * 1024, b' ');
        v.extend_from_slice(b"trailer << /Encrypt 9 0 R >>\n%%EOF");
        let r = precheck_bytes("rahasia.pdf", &v);
        assert_eq!(r.code(), "E6-ENCRYPTED");
    }

    #[test]
    fn mime_dikenali() {
        assert_eq!(mime_for("a.pdf"), "application/pdf");
        assert_eq!(mime_for("a.PNG"), "image/png");
        assert_eq!(mime_for("a.jpeg"), "image/jpeg");
        assert_eq!(mime_for("a.exe"), "application/octet-stream");
    }
}
