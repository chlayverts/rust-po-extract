//! Halaman review — **inti** penelitian human-in-the-loop.
//!
//! Tiga hal yang harus terlihat oleh penguji di halaman ini:
//!
//! 1. **Nilai mesin vs nilai final.** Setiap field menampilkan apa yang dihasilkan
//!    pipeline dan apa yang akhirnya dipakai. Selisih di antaranya adalah data
//!    penelitian, bukan sekadar catatan.
//! 2. **Keyakinan per field** (badge hijau/kuning/merah) berasal dari skor pipeline,
//!    bukan tebakan UI.
//! 3. **Setiap koreksi masuk `audit_entries`** dengan nilai lama dan nilai baru, sehingga
//!    jumlah koreksi dapat dihitung ulang dari database saat menyusun BAB 5.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::web::auth_mw::{view_of, CurrentUser};
use crate::web::handlers::{parse_id, WebError};
use crate::web::templates::{confidence_badge, esc, layout, priority_badge, status_badge};
use crate::web::AppState;
use po_db::models::{ExtractionFieldRow, PoItemRow};

/// Status yang **masih boleh** diberi keputusan akhir.
///
/// Tanpa daftar ini, PO yang sudah `approved` bisa "ditolak" belakangan — dan karena
/// setiap keputusan hanya menulis satu baris audit, jejaknya berbunyi seolah PO itu
/// ditolak sejak awal. Keputusan yang saling bertentangan harus terlihat sebagai
/// keputusan baru pada status baru, bukan sebagai penimpaan diam-diam.
const DECIDABLE: [&str; 4] = ["extracted", "needs_review", "auto_accepted", "draft"];

/// Batas atas satu nilai uang yang boleh disimpan lewat formulir.
///
/// Bukan kehati-hatian teoretis: halaman detail menjumlahkan
/// `subtotal + tax_amount + shipping − discount` untuk memeriksa rumus. Empat nilai yang
/// masing-masing mendekati `i64::MAX` membuat penjumlahan itu **meluap** — panic di build
/// debug, nilai negatif di build release. Satu triliun rupiah jauh di atas PO pengadaan
/// mana pun dan masih menyisakan ruang aman untuk penjumlahan.
const MAX_NOMINAL: i64 = 1_000_000_000_000;

/// Batas atas qty satu item. `parse_qty` mengembalikan `f64`, sehingga deretan angka yang
/// sangat panjang bisa menjadi `inf` — bukan "qty besar", melainkan bukan angka.
const MAX_QTY: f64 = 1_000_000.0;

/// Field tingkat dokumen yang dapat dikoreksi di form.
const DOC_FIELDS: [(&str, &str); 4] = [
    ("po_number", "Nomor PO"),
    ("po_date", "Tanggal PO (YYYY-MM-DD)"),
    ("payment_terms", "Syarat pembayaran"),
    ("notes", "Catatan"),
];

const MONEY_FIELDS: [(&str, &str); 5] = [
    ("subtotal", "Subtotal"),
    ("tax_amount", "PPN"),
    ("shipping", "Pengiriman"),
    ("discount", "Diskon"),
    ("total_amount", "Total"),
];

pub async fn review_form(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    CurrentUser(sess): CurrentUser,
) -> Result<Html<String>, WebError> {
    // Halaman review memuat data keuangan dan tombol keputusan: wajib login. Tanpa
    // pemeriksaan ini pengunjung anonim mendapat halaman 200 berisi nilai PO, dan
    // tombolnya baru ditolak saat dikirim. Ditemukan oleh uji e2e: `/po` sudah
    // dialihkan ke login, `/po/:id/review` belum.
    let sess = sess.ok_or(WebError::Unauthorized)?;
    let view = view_of(Some(&sess));
    let po_id = parse_id(&id)?;

    let po = po_db::repo::get_po(&state.db, po_id)
        .await?
        .ok_or_else(|| WebError::NotFound(format!("Purchase Order #{po_id}")))?;
    let items = po_db::repo::items_of(&state.db, po_id).await?;

    // Field hasil ekstraksi untuk job terakhir PO ini.
    let job = latest_job(&state, po_id).await?;
    let fields = match &job {
        Some(j) => po_db::repo::fields_of_job(&state.db, j.id).await?,
        None => Vec::new(),
    };
    let audit_count = audit_count(&state, po_id).await?;

    let read_only = !sess.role.can_write();
    // Keputusan akhir hanya masuk akal untuk PO yang masih menunggu. Menampilkan tombol
    // "Setujui" pada PO yang sudah disetujui mengundang klik yang pasti gagal (sekarang
    // dijawab 409) — jadi tombolnya diganti keterangan, bukan dibiarkan menipu.
    let bisa_memutuskan = DECIDABLE.contains(&po.status.as_str());

    let mut body = String::with_capacity(16384);
    body.push_str("<section class=\"pagehead\"><div>");
    body.push_str(&format!(
        "<h1>Tinjau {}</h1><p class=\"sub\">Tanggal {} · {} · {}</p></div>",
        esc(&po.po_number),
        esc(&po.po_date),
        status_badge(&po.status),
        priority_badge(&po.priority)
    ));
    body.push_str(&format!(
        "<div class=\"head-actions\"><a class=\"btn ghost\" href=\"/po/{}\">Lihat detail</a></div></section>",
        po_id
    ));

    // --- Ringkasan keputusan mesin ---
    body.push_str("<section class=\"card summary\"><h2>Ringkasan keputusan mesin</h2>");
    match &job {
        Some(j) => {
            body.push_str("<dl class=\"kv\">");
            body.push_str(&format!(
                "<dt>Status job</dt><dd>{}</dd>",
                status_badge(&j.status)
            ));
            body.push_str(&format!(
                "<dt>Keyakinan dokumen</dt><dd>{}</dd>",
                j.overall_confidence
                    .map(confidence_badge)
                    .unwrap_or_else(|| "<span class=\"muted\">belum dihitung</span>".into())
            ));
            body.push_str(&format!(
                "<dt>Mesin</dt><dd><code>{}</code> · <code>{}</code></dd>",
                esc(j.ocr_engine.as_deref().unwrap_or("—")),
                esc(j.llm_model.as_deref().unwrap_or("—"))
            ));
            body.push_str(&format!(
                "<dt>Prompt</dt><dd><code>{}</code></dd>",
                esc(j.prompt_version.as_deref().unwrap_or("—"))
            ));
            body.push_str(&format!("<dt>Waktu</dt><dd>{}</dd>", esc(&j.created_at)));
            body.push_str(&format!(
                "<dt>Koreksi tersimpan</dt><dd>{} entri</dd>",
                audit_count
            ));
            body.push_str("</dl>");
            if let Some(err) = &j.error_message {
                body.push_str(&format!(
                    "<p class=\"warn-text\">Job terakhir gagal: {}</p>",
                    esc(err)
                ));
            }
        }
        None => body.push_str("<p class=\"empty\">PO ini belum punya riwayat ekstraksi. Nilai di bawah berasal dari data yang sudah tersimpan sebelumnya.</p>"),
    }
    body.push_str("<p class=\"sub\">Aturan sistem: hasil ekstraksi <strong>tidak pernah</strong> langsung berstatus disetujui. Persetujuan hanya diberikan manusia lewat tombol di bawah.</p>");
    body.push_str("</section>");

    // Prioritas: tampilkan **dasar** penetapannya, bukan hanya nilainya. Operator yang
    // melihat "mendesak" tanpa asal-usul tidak bisa menilai apakah tanda itu benar.
    // Bila job terakhir menyebut prioritas berbeda dari yang tersimpan, itu ditampilkan
    // sebagai peringatan — bukan diselesaikan diam-diam.
    {
        let sumber_teks = priority_basis(po.priority_source.as_deref());
        body.push_str(&format!(
            "<div class=\"flash info\" role=\"status\">Prioritas: {} {}.</div>",
            priority_badge(&po.priority),
            esc(sumber_teks)
        ));
    }

    if let Some(notice) = params.get("ok") {
        let msg = match notice.as_str() {
            "saved" => "Koreksi tersimpan dan tercatat di jejak audit.",
            "approved" => "PO ditandai disetujui.",
            "rejected" => "PO ditandai ditolak.",
            _ => "Perubahan tersimpan.",
        };
        body.push_str(&format!(
            "<div class=\"flash ok\" role=\"status\">{}</div>",
            esc(msg)
        ));
    }
    // `?err=` berasal dari URL dan tidak boleh dirender apa adanya: tautan
    // `…/review?err=<kalimat meyakinkan>` akan tampil sebagai pesan resmi sistem
    // (bahan phishing). Sama seperti halaman login, alamat hanya memuat **kode**
    // yang dipetakan ke kalimat tetap; kode asing → tidak ada banner.
    if let Some(err) = params.get("err") {
        if let Some(msg) = pesan_galat_review(err) {
            body.push_str(&format!(
                "<div class=\"flash bad\" role=\"alert\">{}</div>",
                esc(msg)
            ));
        }
    }

    if read_only {
        body.push_str("<div class=\"flash info\">Peran Anda hanya dapat melihat. Formulir dinonaktifkan.</div>");
    }

    // Apakah dokumen sumber tersedia? Bila tidak, panel pratinjau diganti keterangan —
    // menampilkan `<iframe>` berisi halaman galat hanya membingungkan operator.
    let has_doc = matches!(
        super::document::source_file(&state, po_id).await,
        Ok(Some(_))
    );

    // --- Tata letak dua kolom: dokumen di kiri, form di kanan ---
    //
    // Panel dokumen dibuat `sticky` agar tetap terlihat saat operator menggulir form
    // yang panjang. Inilah inti kegunaan halaman ini: membandingkan angka di form dengan
    // angka di dokumen asli tanpa berpindah jendela.
    body.push_str("<div class=\"split\">");
    if has_doc {
        body.push_str(&format!(
            "<aside class=\"docpanel\"><div class=\"dochead\"><h2>Dokumen asli</h2>\
             <a class=\"btn ghost small\" href=\"/po/{po_id}/document/download\">Unduh</a></div>\
             <iframe class=\"docframe\" src=\"/po/{po_id}/document\" title=\"Pratinjau dokumen PO\" \
             loading=\"lazy\"></iframe>\
             <p class=\"hint\">Pratinjau memakai berkas sumber terakhir yang diekstraksi. \
             JPEG dirangkai menjadi PDF satu halaman oleh server; PNG ditampilkan langsung.</p></aside>"
        ));
    } else {
        body.push_str(
            "<aside class=\"docpanel\"><div class=\"dochead\"><h2>Dokumen asli</h2></div>\
             <div class=\"docframe placeholder\"><p>Belum ada berkas sumber untuk PO ini.</p>\
             <p class=\"hint\">Berkas muncul setelah PO diunggah lewat <a href=\"/upload\">halaman unggah</a> \
             dan diproses dengan <code>po-app extract-queue</code>.</p></div></aside>",
        );
    }
    body.push_str("<div class=\"reviewpane\">");

    // --- Form koreksi ---
    body.push_str(&format!(
        "<form method=\"post\" action=\"/po/{}/review\" class=\"reviewform{}\">",
        po_id,
        if read_only { " readonly" } else { "" }
    ));

    body.push_str("<section class=\"card\"><h2>Header dokumen</h2><div class=\"rows\">");
    for (name, label) in DOC_FIELDS {
        let current = match name {
            "po_number" => po.po_number.clone(),
            "po_date" => po.po_date.clone(),
            "payment_terms" => po.payment_terms.clone().unwrap_or_default(),
            _ => po.notes.clone().unwrap_or_default(),
        };
        body.push_str(&field_row(
            &fields, name, label, "text", &current, read_only,
        ));
    }
    body.push_str("</div>");
    // Prioritas memakai `<select>`, bukan kolom teks: nilainya hanya dua, dan salah ketik
    // di sini mengubah urutan antrean seluruh tim — bukan sekadar mengoreksi satu angka.
    // `priority_source` diperbarui otomatis menjadi `manual` saat nilainya diubah.
    body.push_str(&format!(
        "<div class=\"row\"><label for=\"f_priority\">Prioritas</label>\
         <div class=\"machine\"><span class=\"muted\">dasar: {}</span></div>\
         <select id=\"f_priority\" name=\"priority\"{}>\
         <option value=\"\">(tidak diubah)</option>\
         <option value=\"normal\"{sel_normal}>Normal</option>\
         <option value=\"urgent\"{sel_urgent}>Mendesak (SEGERA)</option>\
         </select></div>",
        esc(priority_basis(po.priority_source.as_deref())),
        if read_only { " disabled" } else { "" },
        sel_normal = if po.priority == "normal" {
            " selected"
        } else {
            ""
        },
        sel_urgent = if po.priority == "urgent" {
            " selected"
        } else {
            ""
        },
    ));
    body.push_str("</section>");

    body.push_str("<section class=\"card\"><h2>Nominal</h2><div class=\"rows\">");
    for (name, label) in MONEY_FIELDS {
        let current = match name {
            "subtotal" => po.subtotal,
            "tax_amount" => po.tax_amount,
            "shipping" => po.shipping,
            "discount" => po.discount,
            _ => po.total_amount,
        };
        body.push_str(&field_row(
            &fields,
            name,
            label,
            "money",
            &current.to_string(),
            read_only,
        ));
    }
    body.push_str("</div><p class=\"hint\">Nominal dalam rupiah tanpa pemisah, contoh <code>1250000</code>. Nilai kosong dianggap tidak diubah.</p></section>");

    // --- Item ---
    body.push_str("<section class=\"card\"><h2>Item</h2>");
    body.push_str(&item_form(&items, read_only));
    body.push_str("<p class=\"hint\">Uraian item tidak dapat diubah di halaman ini agar jejak audit tetap sederhana; perubahan uraian dilakukan lewat basis data oleh administrator dan tercatat terpisah.</p></section>");

    if !read_only {
        body.push_str("<div class=\"formactions\">");
        body.push_str("<button class=\"btn primary\" type=\"submit\">Simpan koreksi</button>");
        body.push_str("<span class=\"sub\">Hanya field yang berubah yang dicatat.</span>");
        body.push_str("</div>");
    }
    body.push_str("</form>");

    // --- Setujui / tolak (form terpisah: tindakan berbeda, tombol berbeda) ---
    if !read_only && !bisa_memutuskan {
        body.push_str(&format!(
            "<section class=\"card decision\"><h2>Keputusan akhir</h2>\
             <p class=\"sub\">PO ini sudah berstatus {}. Keputusan akhir tidak ditampilkan \
             karena sudah diberikan; jejaknya ada di riwayat audit pada \
             <a href=\"/po/{po_id}\">halaman detail</a>.</p></section>",
            status_badge(&po.status)
        ));
    } else if !read_only {
        body.push_str("<section class=\"card decision\"><h2>Keputusan akhir</h2>");
        body.push_str("<p class=\"sub\">Langkah ini menandai PO sebagai hasil tinjauan manusia. Lakukan setelah koreksi di atas tersimpan.</p>");
        body.push_str("<div class=\"formactions\">");
        body.push_str(&format!(
            "<form method=\"post\" action=\"/po/{}/approve\"><input type=\"hidden\" name=\"decision\" value=\"approved\"><button class=\"btn primary\" type=\"submit\">Setujui PO</button></form>",
            po_id
        ));
        body.push_str(&format!(
            "<form method=\"post\" action=\"/po/{}/approve\" onsubmit=\"return confirm('Tandai PO ini ditolak?');\"><input type=\"hidden\" name=\"decision\" value=\"rejected\"><button class=\"btn danger\" type=\"submit\">Tolak PO</button></form>",
            po_id
        ));
        body.push_str("</div></section>");
    }

    // tutup panel kanan + tata letak dua kolom
    body.push_str("</div></div>");

    Ok(Html(layout(
        &format!("Tinjau {}", po.po_number),
        view.as_ref(),
        "po",
        &body,
    )))
}

/// Kode pesan galat yang dikenali di halaman review.
///
/// Lihat pemakaian di [`review_form`]: `?err=` berasal dari URL, jadi hanya kode
/// yang dipetakan ke kalimat tetap ini yang boleh tampil. Kode asing → `None`
/// (tidak ada banner), bukan teks penyerang yang dirender.
fn pesan_galat_review(kode: &str) -> Option<&'static str> {
    match kode {
        "simpan" => Some("Koreksi tidak dapat disimpan. Periksa kembali isian formulir."),
        "keputusan" => Some("Keputusan tidak dapat disimpan. PO mungkin sudah diputuskan."),
        "sesi" => Some("Sesi berakhir. Silakan masuk lagi."),
        _ => None,
    }
}

/// Label dasar penetapan prioritas, dipakai di halaman tinjauan.
fn priority_basis(source: Option<&str>) -> &'static str {
    match po_core::PrioritySource::from_db(source) {
        po_core::PrioritySource::Dokumen => "terbaca dari dokumen",
        po_core::PrioritySource::Manual => "ditetapkan manual",
        po_core::PrioritySource::Dataset => "dataset sintetis",
        po_core::PrioritySource::TidakDiketahui => "tidak diketahui",
    }
}

fn field_row(
    fields: &[ExtractionFieldRow],
    name: &str,
    label: &str,
    kind: &str,
    current: &str,
    read_only: bool,
) -> String {
    let machine = fields.iter().find(|f| f.field_path == name);
    let mut out = String::with_capacity(512);
    out.push_str("<div class=\"row\">");
    out.push_str(&format!("<label for=\"f_{name}\">{}</label>", esc(label)));

    // Kolom "nilai mesin" — hanya bila ada hasil ekstraksi untuk field ini.
    out.push_str("<div class=\"machine\">");
    match machine {
        Some(f) => {
            let normalized = f.normalized_value.as_deref().or(f.raw_value.as_deref());
            out.push_str(&format!(
                "<span class=\"mval\">{}</span>",
                esc(normalized.unwrap_or("—"))
            ));
            out.push_str(&confidence_badge(f.confidence));
            if let Some(flags) = &f.validation_flags {
                if !flags.trim().is_empty() && flags.trim() != "[]" {
                    out.push_str(&format!(
                        "<span class=\"flags\" title=\"temuan validasi\">{}</span>",
                        esc(flags)
                    ));
                }
            }
            // Tandai bila nilai mesin berbeda dari nilai final (sudah pernah dikoreksi).
            if normalized.map(|n| n != current).unwrap_or(false) {
                out.push_str(
                    "<span class=\"edited\" title=\"sudah dikoreksi operator\">dikoreksi</span>",
                );
            }
        }
        None => out.push_str("<span class=\"muted\">tidak ada nilai mesin</span>"),
    }
    out.push_str("</div>");

    // Kedua cabang `kind` memakai tipe masukan yang sama; `inputmode` yang membedakan.
    let input_type = "text";
    let extra = if kind == "money" {
        " inputmode=\"numeric\" pattern=\"-?[0-9]*\""
    } else {
        ""
    };
    out.push_str(&format!(
        "<input id=\"f_{name}\" name=\"{name}\" type=\"{input_type}\" value=\"{}\"{}{} maxlength=\"200\" autocomplete=\"off\">",
        esc(current),
        extra,
        if read_only { " disabled" } else { "" }
    ));
    out.push_str("</div>");
    out
}

/// Form item: qty, harga satuan, jumlah. `name` berbentuk `item_<id>_<kolom>`.
fn item_form(items: &[PoItemRow], read_only: bool) -> String {
    if items.is_empty() {
        return "<p class=\"empty\">Tidak ada item.</p>".to_string();
    }
    let mut out = String::with_capacity(4096);
    out.push_str("<div class=\"items\">");
    out.push_str("<div class=\"ihead\"><span>#</span><span>Uraian</span><span>Qty</span><span>Harga satuan</span><span>Jumlah</span></div>");
    for it in items {
        let dis = if read_only { " disabled" } else { "" };
        out.push_str("<div class=\"irow\">");
        out.push_str(&format!("<span class=\"ln\">{}</span>", it.line_no));
        out.push_str(&format!(
            "<span class=\"desc\">{}</span>",
            esc(&it.description)
        ));
        // Label terlihat untuk setiap input. Di layar lebar label ini disembunyikan CSS
        // (judul kolom di `.ihead` yang mengambil alih), tetapi di ponsel `.ihead` hilang
        // dan tiga kotak angka tampil tanpa keterangan apa pun — pengguna tidak tahu mana
        // Qty, mana Harga, mana Jumlah. `aria-label` saja tidak menolong pengguna mata.
        out.push_str(&format!(
            "<label class=\"ifield\"><span class=\"ilabel\">Qty</span>\
             <input name=\"item_{}_qty\" value=\"{}\" inputmode=\"decimal\" maxlength=\"20\"{} \
             autocomplete=\"off\" aria-label=\"qty item {}\"></label>",
            it.id,
            super::po_detail::format_qty(it.qty),
            dis,
            it.line_no
        ));
        out.push_str(&format!(
            "<label class=\"ifield\"><span class=\"ilabel\">Harga satuan</span>\
             <input name=\"item_{}_unit_price\" value=\"{}\" inputmode=\"numeric\" maxlength=\"20\"{} \
             autocomplete=\"off\" aria-label=\"harga satuan item {}\"></label>",
            it.id, it.unit_price, dis, it.line_no
        ));
        out.push_str(&format!(
            "<label class=\"ifield\"><span class=\"ilabel\">Jumlah</span>\
             <input name=\"item_{}_line_total\" value=\"{}\" inputmode=\"numeric\" maxlength=\"20\"{} \
             autocomplete=\"off\" aria-label=\"jumlah item {}\"></label>",
            it.id, it.line_total, dis, it.line_no
        ));
        out.push_str("</div>");
    }
    out.push_str("</div>");
    out
}

// ---------------------------------------------------------------------------
// Submit koreksi
// ---------------------------------------------------------------------------

pub async fn review_submit(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Response, WebError> {
    let sess = sess.ok_or(WebError::Unauthorized)?;
    sess.require_write()?;
    let po_id = parse_id(&id)?;

    let po = po_db::repo::get_po(&state.db, po_id)
        .await?
        .ok_or_else(|| WebError::NotFound(format!("Purchase Order #{po_id}")))?;
    let items = po_db::repo::items_of(&state.db, po_id).await?;

    let patch = build_patch(&po, &items, &form)?;

    // Kalau tidak ada satu pun perubahan, jangan menulis apa-apa.
    if patch.items.is_empty()
        && patch.po_number.is_none()
        && patch.po_date.is_none()
        && patch.payment_terms.is_none()
        && patch.notes.is_none()
        && patch.subtotal.is_none()
        && patch.tax_amount.is_none()
        && patch.shipping.is_none()
        && patch.discount.is_none()
        && patch.total_amount.is_none()
        && patch.priority.is_none()
    {
        return Ok(Redirect::to(&format!("/po/{po_id}/review")).into_response());
    }

    // Patch dan jejak auditnya ditulis dalam satu transaksi: koreksi tanpa jejak
    // tidak dapat dipakai menghitung akurasi final untuk BAB 5.
    let job_id = latest_job(&state, po_id).await?.map(|j| j.id);
    let changes = po_db::repo::update_po_from_review_with_audit(
        &state.db,
        po_id,
        &patch,
        job_id,
        Some(sess.user_id),
        "corrected",
    )
    .await?;

    tracing::info!(
        po_id,
        user_id = sess.user_id,
        jumlah_koreksi = changes.len(),
        "koreksi PO disimpan"
    );

    Ok(Redirect::to(&format!("/po/{po_id}/review?ok=saved")).into_response())
}

/// Pembungkus publik untuk JSON API: logika validasi tetap satu sumber.
pub fn build_patch_for_api(
    po: &po_db::models::PurchaseOrderRow,
    items: &[PoItemRow],
    form: &HashMap<String, String>,
) -> Result<po_db::repo::PoPatch, WebError> {
    build_patch(po, items, form)
}

/// Susun `PoPatch` dari form, hanya untuk nilai yang **berbeda** dari yang tersimpan.
///
/// Prinsip: form mengirim seluruh nilai, tetapi patch hanya memuat perubahan. Dengan
/// begitu, audit tidak dipenuhi entri "nilai sama" saat operator hanya mengubah satu
/// field.
fn build_patch(
    po: &po_db::models::PurchaseOrderRow,
    items: &[PoItemRow],
    form: &HashMap<String, String>,
) -> Result<po_db::repo::PoPatch, WebError> {
    let mut patch = po_db::repo::PoPatch::default();

    let text = |key: &str| {
        form.get(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };

    // --- teks ---
    if let Some(v) = text("po_number") {
        if v != po.po_number {
            if v.chars().count() > 64 {
                return Err(WebError::BadRequest(
                    "Nomor PO terlalu panjang (maks 64)".into(),
                ));
            }
            patch.po_number = Some(v);
        }
    }
    if let Some(v) = text("po_date") {
        if v != po.po_date {
            // Validasi tanggal lewat domain, bukan regex ad-hoc.
            if po_core::date::parse_date_iso(&v).is_none() {
                return Err(WebError::BadRequest(format!(
                    "Tanggal '{v}' tidak valid. Gunakan format YYYY-MM-DD."
                )));
            }
            patch.po_date = Some(v);
        }
    }
    // Batas panjang teks bebas. Formulir HTML sudah memasang `maxlength`, tetapi itu
    // hanya berlaku di peramban: permintaan yang dibuat langsung (curl, skrip) melewatinya.
    // Tanpa pemeriksaan ini, 10 MB `notes` masuk ke database dan memperlambat setiap
    // halaman yang menampilkannya.
    if let Some(v) = text("payment_terms") {
        if v.chars().count() > 200 {
            return Err(WebError::BadRequest(
                "Syarat pembayaran terlalu panjang (maks 200 karakter)".into(),
            ));
        }
        if Some(&v) != po.payment_terms.as_ref() {
            patch.payment_terms = Some(v);
        }
    }
    if let Some(v) = text("notes") {
        if v.chars().count() > 2_000 {
            return Err(WebError::BadRequest(
                "Catatan terlalu panjang (maks 2000 karakter)".into(),
            ));
        }
        if Some(&v) != po.notes.as_ref() {
            patch.notes = Some(v);
        }
    }
    // Prioritas manual. Nilai di luar daftar ditolak (bukan diabaikan): operator yang
    // salah pilih harus tahu, karena efeknya mengubah urutan antrean seluruh tim.
    if let Some(v) = text("priority") {
        let p = po_core::Priority::parse(&v)
            .ok_or_else(|| WebError::BadRequest(format!("Prioritas '{v}' tidak dikenal")))?;
        if p != po_core::Priority::from_db_lenient(Some(po.priority.as_str())) {
            patch.priority = Some(p);
        }
    }

    // --- nominal ---
    let money = |key: &str, current: i64, label: &str| -> Result<Option<i64>, WebError> {
        let Some(raw) = form.get(key) else {
            return Ok(None);
        };
        let raw = raw.trim();
        if raw.is_empty() {
            return Ok(None);
        }
        // Dibersihkan dulu: sebagian orang mengetik "1.250.000".
        let parsed = po_core::money::parse_rupiah(raw).ok_or_else(|| {
            WebError::BadRequest(format!("{label} bukan nominal yang dapat dibaca"))
        })?;
        let value = parsed.as_i64();
        if value < 0 {
            return Err(WebError::BadRequest(format!("{label} tidak boleh negatif")));
        }
        if value > MAX_NOMINAL {
            return Err(WebError::BadRequest(format!(
                "{label} melebihi batas wajar (maks Rp {})",
                po_core::money::format_thousands(MAX_NOMINAL)
            )));
        }
        if value == current {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    };

    patch.subtotal = money("subtotal", po.subtotal, "Subtotal")?;
    patch.tax_amount = money("tax_amount", po.tax_amount, "PPN")?;
    patch.shipping = money("shipping", po.shipping, "Pengiriman")?;
    patch.discount = money("discount", po.discount, "Diskon")?;
    patch.total_amount = money("total_amount", po.total_amount, "Total")?;

    // --- item ---
    // Hanya item milik PO ini yang boleh diubah (dicek ulang di repo, dicek juga di sini
    // agar pesan galat jelas).
    let owned: std::collections::HashMap<i64, &PoItemRow> =
        items.iter().map(|i| (i.id, i)).collect();

    for (key, value) in form {
        // Pola: item_<id>_<kolom>
        let Some(rest) = key.strip_prefix("item_") else {
            continue;
        };
        let Some((id_str, column)) = rest.split_once('_') else {
            continue;
        };
        let Ok(item_id) = id_str.parse::<i64>() else {
            continue;
        };

        let Some(item) = owned.get(&item_id) else {
            return Err(WebError::BadRequest(
                "Item yang dikirim bukan bagian dari PO ini".into(),
            ));
        };

        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        let mut entry = patch
            .items
            .iter()
            .find(|i| i.id == item_id)
            .cloned()
            .unwrap_or(po_db::repo::ItemPatch {
                id: item_id,
                qty: None,
                unit_price: None,
                line_total: None,
            });

        match column {
            "qty" => {
                let q = po_core::money::parse_qty(value).ok_or_else(|| {
                    WebError::BadRequest(format!("Qty item {} tidak dapat dibaca", item.line_no))
                })?;
                // `parse_qty` mengembalikan `f64`: deretan angka yang sangat panjang
                // menghasilkan `inf`. Nilai itu bukan "qty besar", ia bukan angka — dan
                // menyimpannya membuat laporan item tidak bisa dibaca.
                if !q.is_finite() {
                    return Err(WebError::BadRequest(format!(
                        "Qty item {} di luar rentang yang dapat dibaca",
                        item.line_no
                    )));
                }
                if q < 0.0 {
                    return Err(WebError::BadRequest("Qty tidak boleh negatif".into()));
                }
                if q > MAX_QTY {
                    return Err(WebError::BadRequest(format!(
                        "Qty item {} melebihi batas wajar (maks 1.000.000)",
                        item.line_no
                    )));
                }
                if (q - item.qty).abs() > f64::EPSILON {
                    entry.qty = Some(q);
                }
            }
            "unit_price" => {
                let v = po_core::money::parse_rupiah(value)
                    .ok_or_else(|| {
                        WebError::BadRequest(format!(
                            "Harga satuan item {} tidak dapat dibaca",
                            item.line_no
                        ))
                    })?
                    .as_i64();
                if v < 0 {
                    return Err(WebError::BadRequest(
                        "Harga satuan tidak boleh negatif".into(),
                    ));
                }
                if v > MAX_NOMINAL {
                    return Err(WebError::BadRequest(format!(
                        "Harga satuan item {} melebihi batas wajar (maks Rp {})",
                        item.line_no,
                        po_core::money::format_thousands(MAX_NOMINAL)
                    )));
                }
                if v != item.unit_price {
                    entry.unit_price = Some(v);
                }
            }
            "line_total" => {
                let v = po_core::money::parse_rupiah(value)
                    .ok_or_else(|| {
                        WebError::BadRequest(format!(
                            "Jumlah item {} tidak dapat dibaca",
                            item.line_no
                        ))
                    })?
                    .as_i64();
                if v < 0 {
                    return Err(WebError::BadRequest(
                        "Jumlah item tidak boleh negatif".into(),
                    ));
                }
                if v > MAX_NOMINAL {
                    return Err(WebError::BadRequest(format!(
                        "Jumlah item {} melebihi batas wajar (maks Rp {})",
                        item.line_no,
                        po_core::money::format_thousands(MAX_NOMINAL)
                    )));
                }
                if v != item.line_total {
                    entry.line_total = Some(v);
                }
            }
            _ => continue, // kolom tak dikenal diabaikan
        }

        // Simpan hanya bila ada perubahan.
        if entry.qty.is_some() || entry.unit_price.is_some() || entry.line_total.is_some() {
            match patch.items.iter().position(|i| i.id == item_id) {
                Some(idx) => patch.items[idx] = entry,
                None => patch.items.push(entry),
            }
        }
    }

    Ok(patch)
}

// ---------------------------------------------------------------------------
// Keputusan akhir: setujui / tolak
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct DecisionForm {
    pub decision: String,
}

pub async fn approve(
    State(state): State<AppState>,
    Path(id): Path<String>,
    CurrentUser(sess): CurrentUser,
    Form(form): Form<DecisionForm>,
) -> Result<Response, WebError> {
    let sess = sess.ok_or(WebError::Unauthorized)?;
    sess.require_write()?;
    let po_id = parse_id(&id)?;

    let (status, action, notice) = match form.decision.as_str() {
        "approved" => ("approved", "accepted", "approved"),
        "rejected" => ("rejected", "rejected", "rejected"),
        other => {
            return Err(WebError::BadRequest(format!(
                "Keputusan '{other}' tidak dikenal"
            )))
        }
    };

    let po = po_db::repo::get_po(&state.db, po_id)
        .await?
        .ok_or_else(|| WebError::NotFound(format!("Purchase Order #{po_id}")))?;

    // Keputusan akhir hanya berlaku untuk PO yang masih menunggu keputusan. Tombol di
    // halaman memang sudah berubah, tetapi tombol bukan aturan: permintaan yang dibuat
    // langsung (curl, atau halaman yang dibiarkan terbuka sejak lama) harus tetap ditolak
    // dengan pesan yang jelas — bukan diterima lalu menimpa keputusan sebelumnya.
    if !DECIDABLE.contains(&po.status.as_str()) {
        return Err(WebError::Conflict(format!(
            "PO ini sudah berstatus '{}'. Keputusan akhir hanya dapat diberikan pada PO yang \
             masih menunggu tinjauan.",
            po.status
        )));
    }

    // Status dan jejak auditnya ditulis dalam satu transaksi: keputusan tanpa jejak
    // tidak dapat dihitung ulang untuk BAB 5, dan jejak tanpa status yang berubah
    // sama buruknya. Keduanya commit bersama atau tidak sama sekali.
    let job_id = latest_job(&state, po_id).await?.map(|j| j.id);
    po_db::repo::set_status_with_audit(
        &state.db,
        po_id,
        status,
        job_id,
        Some(sess.user_id),
        &po.status,
        action,
    )
    .await?;

    tracing::info!(
        po_id,
        user_id = sess.user_id,
        dari = %po.status,
        ke = status,
        "keputusan tinjauan disimpan"
    );

    Ok(Redirect::to(&format!("/po/{po_id}/review?ok={notice}")).into_response())
}

// ---------------------------------------------------------------------------
// Query kecil
// ---------------------------------------------------------------------------

async fn latest_job(
    state: &AppState,
    po_id: i64,
) -> Result<Option<po_db::models::ExtractionJobRow>, WebError> {
    sqlx::query_as::<_, po_db::models::ExtractionJobRow>(
        "SELECT * FROM extraction_jobs WHERE po_id = ?1 ORDER BY id DESC LIMIT 1",
    )
    .bind(po_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| WebError::Internal(e.to_string()))
}

async fn audit_count(state: &AppState, po_id: i64) -> Result<i64, WebError> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM audit_entries WHERE po_id = ?1")
        .bind(po_id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| WebError::Internal(e.to_string()))?;
    Ok(n)
}

/// Pembungkus publik untuk JSON API: logika validasi tetap satu sumber.
#[cfg(test)]
mod tests {
    use super::*;
    use po_db::models::PurchaseOrderRow;

    fn po_contoh() -> PurchaseOrderRow {
        PurchaseOrderRow {
            id: 1,
            po_number: "PO/2026/00001".into(),
            po_date: "2026-09-18".into(),
            supplier_id: Some(1),
            buyer_name: Some("PT Pembeli".into()),
            buyer_npwp: None,
            subtotal: 1_000_000,
            tax_rate: 11.0,
            tax_amount: 110_000,
            shipping: 0,
            discount: 0,
            total_amount: 1_110_000,
            currency: "IDR".into(),
            payment_terms: Some("NET 30".into()),
            delivery_date: None,
            notes: None,
            priority: "normal".into(),
            priority_source: Some("dokumen".into()),
            status: "needs_review".into(),
            created_by: None,
            created_at: "2026-09-18 10:00:00".into(),
            updated_at: "2026-09-18 10:00:00".into(),
        }
    }

    #[test]
    fn patch_prioritas_hanya_untuk_perubahan_nyata() {
        let mut form = std::collections::HashMap::new();
        let items = vec![item_contoh()];

        // Nilai sama dengan yang tersimpan → tidak ada perubahan.
        form.insert("priority".to_string(), "normal".to_string());
        let patch = build_patch(&po_contoh(), &items, &form).expect("patch sah");
        assert!(patch.priority.is_none());

        // Naik ke mendesak → masuk patch.
        form.insert("priority".to_string(), "urgent".to_string());
        let patch = build_patch(&po_contoh(), &items, &form).expect("patch sah");
        assert_eq!(patch.priority, Some(po_core::Priority::Urgent));

        // Nilai tak dikenal ditolak dengan pesan, bukan diabaikan diam-diam: salah pilih
        // di sini mengubah urutan antrean seluruh tim.
        form.insert("priority".to_string(), "paling penting".to_string());
        assert!(build_patch(&po_contoh(), &items, &form).is_err());
    }

    fn item_contoh() -> PoItemRow {
        PoItemRow {
            id: 42,
            po_id: 1,
            line_no: 1,
            description: "Kertas A4".into(),
            qty: 10.0,
            unit: Some("rim".into()),
            unit_price: 50_000,
            line_total: 500_000,
        }
    }

    #[test]
    fn form_tanpa_perubahan_menghasilkan_patch_kosong() {
        let po = po_contoh();
        let items = vec![item_contoh()];
        let mut form = HashMap::new();
        form.insert("po_number".to_string(), "PO/2026/00001".to_string());
        form.insert("subtotal".to_string(), "1000000".to_string());
        form.insert("item_42_qty".to_string(), "10".to_string());

        let patch = build_patch(&po, &items, &form).unwrap();
        assert!(patch.po_number.is_none());
        assert!(patch.subtotal.is_none());
        assert!(
            patch.items.is_empty(),
            "qty sama tidak boleh jadi perubahan"
        );
    }

    #[test]
    fn koreksi_teks_dan_nominal_terdeteksi() {
        let po = po_contoh();
        let items = vec![item_contoh()];
        let mut form = HashMap::new();
        form.insert("payment_terms".to_string(), "NET 45".to_string());
        form.insert("subtotal".to_string(), "1.250.000".to_string());

        let patch = build_patch(&po, &items, &form).unwrap();
        assert_eq!(patch.payment_terms.as_deref(), Some("NET 45"));
        assert_eq!(
            patch.subtotal,
            Some(1_250_000),
            "titik ribuan harus dimengerti"
        );
    }

    #[test]
    fn koreksi_item_dikumpulkan_per_item() {
        let po = po_contoh();
        let items = vec![item_contoh()];
        let mut form = HashMap::new();
        form.insert("item_42_qty".to_string(), "12".to_string());
        form.insert("item_42_unit_price".to_string(), "55000".to_string());

        let patch = build_patch(&po, &items, &form).unwrap();
        assert_eq!(patch.items.len(), 1, "dua kolom item = satu entri patch");
        let it = &patch.items[0];
        assert_eq!(it.id, 42);
        assert_eq!(it.qty, Some(12.0));
        assert_eq!(it.unit_price, Some(55_000));
        assert!(it.line_total.is_none());
    }

    #[test]
    fn item_milik_po_lain_ditolak() {
        let po = po_contoh();
        let items = vec![item_contoh()];
        let mut form = HashMap::new();
        form.insert("item_999_qty".to_string(), "5".to_string());

        let err = build_patch(&po, &items, &form).unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));
    }

    #[test]
    fn tanggal_tidak_valid_ditolak() {
        let po = po_contoh();
        let mut form = HashMap::new();
        form.insert("po_date".to_string(), "2026-02-31".to_string());
        assert!(matches!(
            build_patch(&po, &[], &form).unwrap_err(),
            WebError::BadRequest(_)
        ));

        let mut ok = HashMap::new();
        ok.insert("po_date".to_string(), "2026-10-01".to_string());
        assert_eq!(
            build_patch(&po, &[], &ok).unwrap().po_date.as_deref(),
            Some("2026-10-01")
        );
    }

    #[test]
    fn nominal_negatif_dan_sampah_ditolak() {
        let po = po_contoh();
        let mut neg = HashMap::new();
        neg.insert("total_amount".to_string(), "-5".to_string());
        assert!(build_patch(&po, &[], &neg).is_err());

        let mut junk = HashMap::new();
        junk.insert("subtotal".to_string(), "bukan angka".to_string());
        assert!(build_patch(&po, &[], &junk).is_err());
    }

    #[test]
    fn field_kosong_diabaikan_bukan_menjadi_nol() {
        let po = po_contoh();
        let mut form = HashMap::new();
        form.insert("notes".to_string(), "   ".to_string());
        form.insert("shipping".to_string(), "".to_string());

        let patch = build_patch(&po, &[], &form).unwrap();
        assert!(patch.notes.is_none(), "spasi saja bukan nilai");
        assert!(patch.shipping.is_none(), "kosong bukan 0");
    }

    #[test]
    fn qty_negatif_ditolak() {
        let po = po_contoh();
        let items = vec![item_contoh()];
        let mut form = HashMap::new();
        form.insert("item_42_qty".to_string(), "-1".to_string());
        assert!(build_patch(&po, &items, &form).is_err());
    }
}
