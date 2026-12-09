//! Halaman daftar PO dengan filter, pencarian, dan paginasi.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::response::Html;

use crate::web::auth_mw::{view_of, CurrentUser};
use crate::web::handlers::WebError;
use crate::web::templates::{esc, layout, priority_badge, status_badge};
use crate::web::AppState;

const PER_PAGE: i64 = 20;

/// Status yang boleh difilter (whitelist). Nilai di luar daftar diabaikan — bukan
/// diteruskan ke SQL — sehingga permintaan aneh tidak menghasilkan halaman kosong
/// yang membingungkan.
/// Sumber tunggal daftar status: `po_db::repo::PO_STATUSES` (dijaga `CHECK` di skema).
const STATUSES: [&str; 6] = po_db::repo::PO_STATUSES;

pub async fn po_list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
    CurrentUser(sess): CurrentUser,
) -> Result<Html<String>, WebError> {
    // Daftar PO adalah halaman kerja internal. Dulu halaman ini terbuka tanpa login
    // (hanya tombol aksinya yang ditolak); uji e2e menangkapnya sebagai kebocoran data.
    let Some(sess) = sess else {
        return Err(WebError::Unauthorized);
    };
    let view = view_of(Some(&sess));

    let page = params
        .get("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p >= 1)
        .unwrap_or(1);

    let status_raw = params
        .get("status")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let status = if STATUSES.contains(&status_raw.as_str()) {
        Some(status_raw.clone())
    } else {
        None
    };
    let search = params
        .get("q")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= 100);

    // Filter prioritas: hanya dua nilai sah. Nilai lain (termasuk "semua") diabaikan,
    // sehingga URL aneh tidak menghasilkan daftar kosong yang membingungkan.
    let priority_raw = params
        .get("priority")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let priority = po_core::Priority::parse(&priority_raw);

    let mut filter = po_db::repo::PoFilter::page(page, PER_PAGE);
    filter.status = status.clone();
    filter.search = search.clone();
    filter.priority = priority;

    let total = po_db::repo::count_pos(&state.db, &filter).await?;
    // Berapa berkas yang belum punya hasil ekstraksi. Tanpa angka ini, "berkas saya tidak
    // muncul" tidak bisa dibedakan dari "worker antrean berhenti".
    let menunggu = po_db::repo::count_pending_uploads(&state.db).await?;
    let rows = po_db::repo::list_pos(&state.db, &filter).await?;
    let pages = if total == 0 {
        1
    } else {
        (total + PER_PAGE - 1) / PER_PAGE
    };

    let mut body = String::with_capacity(8192);
    body.push_str("<section class=\"pagehead\"><h1>Purchase Order</h1>");
    body.push_str(&format!(
        "<p class=\"sub\">{} dokumen cocok dengan filter.</p></section>",
        total
    ));

    if menunggu > 0 {
        body.push_str(&format!(
            "<p class=\"hint\">{} berkas belum punya hasil ekstraksi — worker antrean \
             memprosesnya otomatis. Bila angka ini tidak berubah, periksa service \
             <code>worker</code> (<code>docker compose logs --tail=20 worker</code>).</p>",
            menunggu
        ));
    }

    // Form filter. Metode GET agar hasil bisa di-bookmark dan dibagikan.
    body.push_str("<form class=\"card filters\" method=\"get\" action=\"/po\">");
    body.push_str("<div class=\"field\"><label for=\"q\">Cari nomor PO</label>");
    body.push_str(&format!(
        "<input id=\"q\" name=\"q\" type=\"search\" maxlength=\"100\" placeholder=\"PO/2026/…\" value=\"{}\">",
        esc(search.as_deref().unwrap_or(""))
    ));
    body.push_str("</div><div class=\"field\"><label for=\"status\">Status</label>");
    body.push_str("<select id=\"status\" name=\"status\"><option value=\"\">Semua status</option>");
    for s in STATUSES {
        let sel = if status.as_deref() == Some(s) {
            " selected"
        } else {
            ""
        };
        body.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            s,
            sel,
            esc(status_label(s))
        ));
    }
    body.push_str("</select></div>");
    body.push_str("<div class=\"field\"><label for=\"priority\">Prioritas</label>");
    body.push_str(
        "<select id=\"priority\" name=\"priority\"><option value=\"\">Semua prioritas</option>",
    );
    for (val, label) in [("urgent", "Mendesak saja"), ("normal", "Normal saja")] {
        let sel = if priority.map(|p| p.as_str()) == Some(val) {
            " selected"
        } else {
            ""
        };
        body.push_str(&format!("<option value=\"{val}\"{sel}>{label}</option>"));
    }
    body.push_str("</select></div>");
    body.push_str(
        "<div class=\"field actions\"><button class=\"btn\" type=\"submit\">Terapkan</button>",
    );
    body.push_str("<a class=\"btn ghost\" href=\"/po\">Reset</a></div>");
    body.push_str("</form>");

    if rows.is_empty() {
        body.push_str("<section class=\"card\"><p class=\"empty\">Tidak ada PO yang cocok. Coba longgarkan filter.</p></section>");
    } else {
        body.push_str("<section class=\"card\"><table class=\"tbl\"><thead><tr>");
        body.push_str("<th>Nomor PO</th><th>Prioritas</th><th>Tanggal</th><th>Pemasok</th>");
        body.push_str(
            "<th class=\"num\">Subtotal</th><th class=\"num\">PPN</th><th class=\"num\">Total</th>",
        );
        body.push_str("<th>Status</th><th></th></tr></thead><tbody>");
        for entry in &rows {
            let po = &entry.po;
            body.push_str("<tr>");
            body.push_str(&format!(
                "<td><a href=\"/po/{}\">{}</a></td>",
                po.id,
                esc(&po.po_number)
            ));
            body.push_str(&format!("<td>{}</td>", priority_badge(&po.priority)));
            body.push_str(&format!("<td>{} </td>", esc(&po.po_date)));
            body.push_str(&format!(
                "<td>{}</td>",
                esc(entry.supplier_name.as_deref().unwrap_or("—"))
            ));
            body.push_str(&format!(
                "<td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num strong\">{}</td>",
                po_core::money::format_thousands(po.subtotal),
                po_core::money::format_thousands(po.tax_amount),
                po_core::money::format_thousands(po.total_amount)
            ));
            body.push_str(&format!("<td>{}</td>", status_badge(&po.status)));
            body.push_str(&format!(
                "<td><a class=\"btn small ghost\" href=\"/po/{}/review\">Tinjau</a></td>",
                po.id
            ));
            body.push_str("</tr>");
        }
        body.push_str("</tbody></table></section>");

        // Paginasi — tautan mempertahankan filter yang aktif.
        if pages > 1 {
            body.push_str("<nav class=\"pager\">");
            let link = |p: i64, label: &str| {
                let mut url = format!("/po?page={p}");
                if let Some(s) = &status {
                    url.push_str(&format!("&status={}", urlencode(s)));
                }
                if let Some(q) = &search {
                    url.push_str(&format!("&q={}", urlencode(q)));
                }
                if let Some(p) = priority {
                    url.push_str(&format!("&priority={}", p.as_str()));
                }
                format!("<a class=\"btn ghost small\" href=\"{url}\">{label}</a>")
            };
            if page > 1 {
                body.push_str(&link(page - 1, "‹ Sebelumnya"));
            }
            body.push_str(&format!(
                "<span class=\"pageno\">Halaman {} dari {}</span>",
                page, pages
            ));
            if page < pages {
                body.push_str(&link(page + 1, "Berikutnya ›"));
            }
            body.push_str("</nav>");
        }
    }

    Ok(Html(layout("Purchase Order", view.as_ref(), "po", &body)))
}

fn status_label(s: &str) -> &'static str {
    match s {
        "draft" => "Draf",
        "extracted" => "Terekstrak",
        "needs_review" => "Perlu ditinjau",
        "auto_accepted" => "Diterima otomatis",
        "approved" => "Disetujui",
        "rejected" => "Ditolak",
        _ => "Lainnya",
    }
}

/// Encode nilai kueri minimal (aman untuk URL di atribut href).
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
    fn urlencode_mengamankan_karakter_khusus() {
        assert_eq!(urlencode("PO/2026/00001"), "PO%2F2026%2F00001");
        assert_eq!(urlencode("a b"), "a%20b");
        assert_eq!(urlencode("abc-123_~."), "abc-123_~.");
        // Tidak boleh ada karakter yang bisa keluar dari atribut href
        let jahat = urlencode("\"><script>");
        assert!(!jahat.contains('<'));
        assert!(!jahat.contains('"'));
    }

    #[test]
    fn status_label_lengkap() {
        for s in STATUSES {
            assert_ne!(status_label(s), "Lainnya", "status {s} harus punya label");
        }
    }
}
