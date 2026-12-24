//! Halaman dasbor: ringkasan angka + antrean tinjauan.

use axum::extract::State;
use axum::response::Html;

use crate::web::auth_mw::{view_of, CurrentUser};
use crate::web::handlers::WebError;
use crate::web::templates::{esc, layout, priority_badge, status_badge};
use crate::web::AppState;

pub async fn dashboard(
    State(state): State<AppState>,
    CurrentUser(sess): CurrentUser,
) -> Result<Html<String>, WebError> {
    // Dasbor menampilkan nilai pengadaan dan antrean kerja: wajib login, sama seperti
    // daftar PO. Halaman login tetap satu-satunya halaman publik (selain /healthz).
    let sess = sess.ok_or(WebError::Unauthorized)?;
    let view = view_of(Some(&sess));

    let stats = po_db::repo::dashboard_stats(&state.db).await?;

    // Antrean tinjauan: yang berstatus needs_review, **mendesak lebih dulu** lalu
    // tanggal terbaru (urutan ini dijaga `repo::list_pos`, bukan disusun di sini —
    // kalau disusun di sini, tabel /po dan dasbor bisa berbeda urutan).
    let mut filter = po_db::repo::PoFilter::page(1, 8);
    filter.status = Some("needs_review".to_string());
    let queue = po_db::repo::list_pos(&state.db, &filter).await?;

    let mut body = String::with_capacity(8192);
    body.push_str("<section class=\"pagehead\">");
    body.push_str("<h1>Dasbor pengadaan</h1>");
    body.push_str(
        "<p class=\"sub\">Ringkasan Purchase Order dan antrean yang menunggu tinjauan manusia.</p>",
    );
    body.push_str("</section>");

    // Kartu statistik
    body.push_str("<section class=\"grid stats\">");
    let card = |label: &str, value: String, note: &str, tone: &str| {
        format!(
            "<div class=\"card stat {tone}\"><div class=\"k\">{label}</div>\
             <div class=\"v\">{value}</div><div class=\"n\">{note}</div></div>"
        )
    };
    body.push_str(&card(
        "Total Purchase Order",
        stats.total_po.to_string(),
        "seluruh dokumen tersimpan",
        "",
    ));
    body.push_str(&card(
        "Nilai tercatat",
        format!(
            "<span class=\"money\">Rp {}</span>",
            po_core::money::format_thousands(stats.total_value)
        ),
        "jumlah total_amount",
        "",
    ));
    body.push_str(&card(
        "Menunggu tinjauan",
        stats.needs_review.to_string(),
        "butuh keputusan operator",
        "tone-warn",
    ));
    // Kartu prioritas: angka "menunggu tinjauan" tidak memberi tahu apakah ada yang
    // harus didahulukan. Nol ditampilkan sebagai nol (bukan "—") karena itu kabar baik
    // yang perlu terlihat.
    body.push_str(&card(
        "Mendesak di antrean",
        stats.urgent_waiting.to_string(),
        "PO bertanda SEGERA",
        if stats.urgent_waiting > 0 {
            "tone-bad"
        } else {
            "tone-ok"
        },
    ));
    body.push_str(&card(
        "Diterima otomatis",
        stats.auto_accepted.to_string(),
        "lolos ambang keyakinan",
        "tone-ok",
    ));
    let mean = stats
        .mean_confidence
        .map(|m| format!("{:.2}", m))
        .unwrap_or_else(|| "—".to_string());
    body.push_str(&card(
        "Rata-rata keyakinan",
        mean,
        "seluruh field terekstraksi",
        "",
    ));
    body.push_str(&card(
        "Koreksi operator",
        format!("{}", stats.audit_corrections),
        "entri audit 'corrected'",
        "",
    ));
    body.push_str("</section>");

    // Penjelasan angka — penting agar penguji paham apa yang dihitung
    body.push_str("<section class=\"card note\">");
    body.push_str("<h2>Membaca angka di atas</h2><ul>");
    body.push_str("<li><strong>Diterima otomatis</strong> berarti sistem menilai hasil ekstraksi cukup yakin, bukan bahwa PO sudah disetujui. Persetujuan tetap dilakukan manusia.</li>");
    body.push_str("<li><strong>Koreksi operator</strong> menghitung setiap perubahan nilai oleh manusia. Angka ini adalah bahan utama analisis human-in-the-loop pada BAB 5.</li>");
    body.push_str(&format!(
        "<li>Status <em>disetujui</em> saat ini {} dokumen.</li>",
        stats.approved
    ));
    if stats.urgent_waiting > 0 {
        body.push_str(&format!(
            "<li class=\"warn-text\"><strong>{} PO mendesak</strong> menunggu tinjauan. \
             Antrean di bawah sudah mendahulukannya; tautan \"Lihat semua\" memakai urutan \
             yang sama.</li>",
            stats.urgent_waiting
        ));
    }
    if stats.failed_jobs > 0 {
        body.push_str(&format!(
            "<li class=\"warn-text\">{} pekerjaan ekstraksi gagal — periksa \
             <code>docker compose logs --tail=50 worker</code>, lalu jalankan \
             <code>po-app retry-failed</code> untuk mencoba lagi.</li>",
            stats.failed_jobs
        ));
    }
    body.push_str("</ul></section>");

    // Antrean tinjauan
    body.push_str("<section class=\"card\">");
    body.push_str("<div class=\"cardhead\"><h2>Antrean tinjauan</h2>");
    body.push_str("<a class=\"btn ghost\" href=\"/po?status=needs_review\">Lihat semua</a></div>");
    if queue.is_empty() {
        body.push_str("<p class=\"empty\">Tidak ada PO yang menunggu tinjauan. 🎉</p>");
    } else {
        body.push_str("<table class=\"tbl\"><thead><tr><th>Nomor PO</th><th>Prioritas</th><th>Tanggal</th><th>Pemasok</th><th class=\"num\">Total</th><th>Status</th><th></th></tr></thead><tbody>");
        for entry in &queue {
            let po = &entry.po;
            body.push_str("<tr>");
            body.push_str(&format!(
                "<td><a href=\"/po/{}\">{}</a></td>",
                po.id,
                esc(&po.po_number)
            ));
            body.push_str(&format!("<td>{}</td>", priority_badge(&po.priority)));
            body.push_str(&format!("<td>{}</td>", esc(&po.po_date)));
            body.push_str(&format!(
                "<td>{}</td>",
                esc(entry.supplier_name.as_deref().unwrap_or("—"))
            ));
            body.push_str(&format!(
                "<td class=\"num\">Rp {}</td>",
                po_core::money::format_thousands(po.total_amount)
            ));
            body.push_str(&format!("<td>{}</td>", status_badge(&po.status)));
            body.push_str(&format!(
                "<td><a class=\"btn small\" href=\"/po/{}/review\">Tinjau</a></td>",
                po.id
            ));
            body.push_str("</tr>");
        }
        body.push_str("</tbody></table>");
    }
    body.push_str("</section>");

    // Kesiapan sistem
    body.push_str("<section class=\"card note\">");
    body.push_str("<h2>Konfigurasi aktif</h2><p class=\"sub\">");
    body.push_str(&format!(
        "Mesin OCR: <code>{}</code> · Model bahasa: <code>{}</code>",
        esc(&state.ocr_engine),
        esc(&state.llm_model)
    ));
    body.push_str("</p><p class=\"sub\">Nilai <code>mock</code> menandakan sistem berjalan tanpa layanan eksternal — hasil ekstraksi berasal dari baseline heuristik, bukan LLM sungguhan. Bandingkan keduanya sebelum menarik kesimpulan.</p></section>");

    Ok(Html(layout("Dasbor", view.as_ref(), "dashboard", &body)))
}
