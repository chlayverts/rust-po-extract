//! Halaman detail PO: header, item, riwayat job ekstraksi, dan jejak audit.

use axum::extract::{Path, State};
use axum::response::Html;

use crate::web::auth_mw::{view_of, CurrentUser};
use crate::web::handlers::{parse_id, WebError};
use crate::web::templates::{confidence_badge, esc, layout, status_badge};
use crate::web::AppState;
use po_db::models::{AuditEntryRow, ExtractionJobRow, PoItemRow, PurchaseOrderRow};

pub async fn po_detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
) -> Result<Html<String>, WebError> {
    // Detail PO memuat nominal, NPWP, dan jejak audit: sama seperti halaman review,
    // halaman ini tidak boleh terbuka untuk pengunjung anonim.
    let Some(sess) = sess else {
        return Err(WebError::Unauthorized);
    };
    let view = view_of(Some(&sess));
    let po_id = parse_id(&id)?;

    let po = po_db::repo::get_po(&state.db, po_id)
        .await?
        .ok_or_else(|| WebError::NotFound(format!("Purchase Order #{po_id}")))?;
    let items = po_db::repo::items_of(&state.db, po_id).await?;

    let supplier_name = match po.supplier_id {
        Some(sid) => sqlx::query_as::<_, (String,)>("SELECT name FROM suppliers WHERE id = ?1")
            .bind(sid)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| WebError::Internal(e.to_string()))?
            .map(|r| r.0),
        None => None,
    };

    let jobs = jobs_for_po(&state, po_id).await?;
    let audits = audits_for_po(&state, po_id).await?;

    let mut body = String::with_capacity(12288);
    body.push_str("<section class=\"pagehead\"><div>");
    body.push_str(&format!(
        "<h1>{}</h1><p class=\"sub\">Tanggal {} · {}</p></div>",
        esc(&po.po_number),
        esc(&po.po_date),
        status_badge(&po.status)
    ));
    body.push_str("<div class=\"head-actions\">");
    body.push_str(&format!(
        "<a class=\"btn\" href=\"/po/{}/review\">Tinjau &amp; koreksi</a>",
        po.id
    ));
    body.push_str("<a class=\"btn ghost\" href=\"/po\">Daftar PO</a>");
    body.push_str("</div></section>");

    // --- Header PO ---
    body.push_str("<section class=\"card\">");
    body.push_str("<h2>Identitas dokumen</h2><dl class=\"kv\">");
    let kv = |k: &str, v: String| format!("<dt>{k}</dt><dd>{v}</dd>");
    // Bila belum tertaut ke master data, tampilkan nama yang **terbaca dari dokumen**
    // (disimpan di `notes` oleh pipeline) alih-alih "belum dikenali". Dua kegagalan
    // berbeda — "tidak ada di dokumen" vs "ada tetapi belum dicocokkan" — tidak boleh
    // terlihat sama, karena tindakan operatornya berbeda.
    let pemasok_tampil = match supplier_name.as_deref() {
        Some(n) => n.to_string(),
        None => nama_terbaca(&po.notes).unwrap_or_else(|| "belum dikenali".to_string()),
    };
    body.push_str(&kv("Pemasok", esc(&pemasok_tampil)));
    body.push_str(&kv("Pembeli", esc(po.buyer_name.as_deref().unwrap_or("—"))));
    body.push_str(&kv(
        "NPWP pembeli",
        esc(po.buyer_npwp.as_deref().unwrap_or("—")),
    ));
    body.push_str(&kv("Mata uang", esc(&po.currency)));
    body.push_str(&kv(
        "Syarat pembayaran",
        esc(po.payment_terms.as_deref().unwrap_or("—")),
    ));
    body.push_str(&kv(
        "Tanggal kirim",
        esc(po.delivery_date.as_deref().unwrap_or("—")),
    ));
    body.push_str(&kv("Catatan", esc(po.notes.as_deref().unwrap_or("—"))));
    body.push_str(&kv("Terakhir diperbarui", esc(&po.updated_at)));
    body.push_str("</dl></section>");

    // --- Nominal ---
    body.push_str("<section class=\"card\"><h2>Nominal</h2><table class=\"tbl amounts\"><tbody>");
    let row = |label: &str, value: i64, strong: bool| {
        format!(
            "<tr class=\"{}\"><th>{label}</th><td class=\"num\">Rp {}</td></tr>",
            if strong { "total" } else { "" },
            po_core::money::format_thousands(value)
        )
    };
    body.push_str(&row("Subtotal", po.subtotal, false));
    body.push_str(&format!(
        "<tr><th>PPN ({:.0}%)</th><td class=\"num\">Rp {}</td></tr>",
        po.tax_rate,
        po_core::money::format_thousands(po.tax_amount)
    ));
    if po.shipping != 0 {
        body.push_str(&row("Pengiriman", po.shipping, false));
    }
    if po.discount != 0 {
        body.push_str(&row("Diskon", -po.discount, false));
    }
    body.push_str(&row("Total", po.total_amount, true));
    body.push_str("</tbody></table>");

    // Rumus dijelaskan eksplisit agar penguji dapat memeriksa sendiri.
    let recomputed = po.subtotal + po.tax_amount + po.shipping - po.discount;
    if recomputed != po.total_amount {
        body.push_str(&format!(
            "<p class=\"warn-text\">Subtotal + PPN + kirim − diskon = {} , sedangkan total tersimpan {}. Selisih ini perlu ditinjau.</p>",
            po_core::money::format_thousands(recomputed),
            po_core::money::format_thousands(po.total_amount)
        ));
    } else {
        body.push_str("<p class=\"sub\">Subtotal + PPN + pengiriman − diskon sama dengan total tersimpan.</p>");
    }
    body.push_str("</section>");

    // --- Item ---
    body.push_str("<section class=\"card\"><h2>Item (");
    body.push_str(&items.len().to_string());
    body.push_str(")</h2>");
    body.push_str(&item_table(&items));
    body.push_str("</section>");

    // --- Job ekstraksi ---
    body.push_str("<section class=\"card\"><h2>Riwayat ekstraksi</h2>");
    if jobs.is_empty() {
        body.push_str("<p class=\"empty\">Belum ada ekstraksi tercatat untuk PO ini.</p>");
    } else {
        body.push_str("<table class=\"tbl\"><thead><tr><th>#</th><th>Status</th><th>OCR</th><th>LLM</th><th>Keyakinan</th><th>Waktu</th></tr></thead><tbody>");
        for j in &jobs {
            body.push_str("<tr>");
            body.push_str(&format!("<td>{}</td>", j.id));
            body.push_str(&format!("<td>{}</td>", status_badge(&j.status)));
            body.push_str(&format!(
                "<td>{}</td>",
                esc(j.ocr_engine.as_deref().unwrap_or("—"))
            ));
            body.push_str(&format!(
                "<td>{}</td>",
                esc(&format!(
                    "{} / {}",
                    j.llm_provider.as_deref().unwrap_or("—"),
                    j.llm_model.as_deref().unwrap_or("—")
                ))
            ));
            body.push_str(&format!(
                "<td>{}</td>",
                j.overall_confidence
                    .map(confidence_badge)
                    .unwrap_or_else(|| "<span class=\"muted\">—</span>".to_string())
            ));
            body.push_str(&format!("<td>{}</td>", esc(&j.created_at)));
            body.push_str("</tr>");
        }
        body.push_str("</tbody></table>");
        body.push_str("<p class=\"sub\">Teks OCR mentah tidak ditampilkan penuh di halaman ini agar tabel tetap terbaca; gunakan <code>po-app extract --dump-text</code> untuk berkas lengkapnya.</p>");
    }
    body.push_str("</section>");

    // --- Audit ---
    body.push_str("<section class=\"card\"><h2>Jejak audit</h2>");
    body.push_str(&audit_table(&audits));
    body.push_str("</section>");

    Ok(Html(layout(&po.po_number, view.as_ref(), "po", &body)))
}

/// Tabel item — dipakai juga oleh halaman review? Tidak: review memakai form.
fn item_table(items: &[PoItemRow]) -> String {
    if items.is_empty() {
        return "<p class=\"empty\">Tidak ada item tercatat.</p>".to_string();
    }
    let mut out = String::with_capacity(2048);
    out.push_str("<table class=\"tbl\"><thead><tr><th>#</th><th>Uraian</th><th class=\"num\">Qty</th><th>Satuan</th><th class=\"num\">Harga satuan</th><th class=\"num\">Jumlah</th></tr></thead><tbody>");
    for it in items {
        out.push_str("<tr>");
        out.push_str(&format!("<td>{}</td>", it.line_no));
        out.push_str(&format!("<td>{}</td>", esc(&it.description)));
        out.push_str(&format!("<td class=\"num\">{}</td>", format_qty(it.qty)));
        out.push_str(&format!(
            "<td>{}</td>",
            esc(it.unit.as_deref().unwrap_or("—"))
        ));
        out.push_str(&format!(
            "<td class=\"num\">{}</td>",
            po_core::money::format_thousands(it.unit_price)
        ));
        out.push_str(&format!(
            "<td class=\"num\">{}</td>",
            po_core::money::format_thousands(it.line_total)
        ));
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    out
}

/// Format qty: hindari `2.000` palsu untuk bilangan bulat.
pub fn format_qty(q: f64) -> String {
    if (q.fract()).abs() < f64::EPSILON {
        format!("{}", q as i64)
    } else {
        let s = format!("{q:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn audit_table(audits: &[AuditEntryRow]) -> String {
    if audits.is_empty() {
        return "<p class=\"empty\">Belum ada koreksi. Nilai pada halaman ini masih persis seperti hasil ekstraksi.</p>".to_string();
    }
    let mut out = String::with_capacity(2048);
    out.push_str("<table class=\"tbl\"><thead><tr><th>Waktu</th><th>Field</th><th>Nilai mesin</th><th>Nilai final</th><th>Tindakan</th></tr></thead><tbody>");
    for a in audits {
        out.push_str("<tr>");
        out.push_str(&format!("<td>{}</td>", esc(&a.created_at)));
        out.push_str(&format!("<td><code>{}</code></td>", esc(&a.field_path)));
        out.push_str(&format!(
            "<td class=\"old\">{}</td>",
            esc(a.machine_value.as_deref().unwrap_or("—"))
        ));
        out.push_str(&format!(
            "<td class=\"new\">{}</td>",
            esc(a.final_value.as_deref().unwrap_or("—"))
        ));
        out.push_str(&format!("<td>{}</td>", audit_action_label(&a.action)));
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    out
}

fn audit_action_label(action: &str) -> String {
    let (cls, label) = match action {
        "corrected" => ("badge warn", "dikoreksi"),
        "accepted" => ("badge ok", "diterima"),
        "rejected" => ("badge bad", "ditolak"),
        other => ("badge", other),
    };
    format!("<span class=\"{cls}\">{}</span>", esc(label))
}

async fn jobs_for_po(state: &AppState, po_id: i64) -> Result<Vec<ExtractionJobRow>, WebError> {
    sqlx::query_as::<_, ExtractionJobRow>(
        "SELECT * FROM extraction_jobs WHERE po_id = ?1 ORDER BY id DESC",
    )
    .bind(po_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| WebError::Internal(e.to_string()))
}

async fn audits_for_po(state: &AppState, po_id: i64) -> Result<Vec<AuditEntryRow>, WebError> {
    sqlx::query_as::<_, AuditEntryRow>(
        "SELECT * FROM audit_entries WHERE po_id = ?1 ORDER BY id DESC LIMIT 100",
    )
    .bind(po_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| WebError::Internal(e.to_string()))
}

/// Dipakai handler review untuk memuat ulang PO setelah simpan.
pub async fn load_po(state: &AppState, po_id: i64) -> Result<PurchaseOrderRow, WebError> {
    po_db::repo::get_po(&state.db, po_id)
        .await?
        .ok_or_else(|| WebError::NotFound(format!("Purchase Order #{po_id}")))
}

/// Ambil "Pemasok terbaca: X" dari catatan PO (lihat `pipeline::catatan_dengan_pemasok`).
fn nama_terbaca(notes: &Option<String>) -> Option<String> {
    notes.as_deref()?.lines().find_map(|baris| {
        baris
            .trim()
            .strip_prefix("Pemasok terbaca:")
            .map(|nama| nama.trim().to_string())
            .filter(|nama| !nama.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_qty_bulat_tanpa_desimal_palsu() {
        assert_eq!(format_qty(2.0), "2");
        assert_eq!(format_qty(10.0), "10");
        assert_eq!(format_qty(1000.0), "1000");
    }

    #[test]
    fn format_qty_pecahan_dipertahankan() {
        assert_eq!(format_qty(2.5), "2.5");
        assert_eq!(format_qty(0.75), "0.75");
        assert_eq!(format_qty(1.125), "1.125");
    }

    #[test]
    fn audit_action_label_tidak_bocor_html() {
        let l = audit_action_label("corrected");
        assert!(l.contains("dikoreksi"));
        assert!(l.contains("badge warn"));
        // nilai tak dikenal tetap di-escape
        let x = audit_action_label("<img>");
        assert!(!x.contains("<img>"));
    }
}

