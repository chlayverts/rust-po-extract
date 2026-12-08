//! Render HTML tanpa mesin template eksternal.
//!
//! Pilihan ini diambil sadar: `askama` menambah satu langkah kompilasi dan direktori
//! template yang harus ada saat build. Untuk 6 halaman, fungsi Rust biasa lebih mudah
//! diperiksa dan **tidak mungkin** menghasilkan HTML yang lolos tanpa escape.
//!
//! Aturan yang dipegang seluruh modul ini: **setiap** nilai yang berasal dari database,
//! form, atau OCR harus melewati `esc()`. Tidak ada pengecualian — termasuk atribut dan
//! URL, karena `esc()` meng-escape `& < > " '` sekaligus.

use std::fmt::Write as _;

/// Escape teks untuk konteks HTML (elemen maupun atribut ber-tanda-kutip).
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Data pengguna untuk header halaman.
#[derive(Debug, Clone, Default)]
pub struct SessionView {
    pub name: String,
    pub role_label: String,
    pub can_write: bool,
    pub is_admin: bool,
}

/// Bungkus isi halaman dalam layout bersama.
///
/// `active` dipakai untuk menyorot menu aktif (`dashboard`, `po`, `upload`).
pub fn layout(title: &str, session: Option<&SessionView>, active: &str, body: &str) -> String {
    let mut html = String::with_capacity(4096);
    html.push_str("<!DOCTYPE html>\n<html lang=\"id\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = write!(html, "<title>{} · PO Extractor</title>\n", esc(title));
    html.push_str("<link rel=\"stylesheet\" href=\"/static/app.css\">\n");
    html.push_str("</head>\n<body>\n");

    html.push_str("<header class=\"topbar\"><div class=\"wrap\">");
    html.push_str("<a class=\"brand\" href=\"/\">PO<span>Extractor</span></a>");
    html.push_str("<nav>");
    let item = |href: &str, label: &str, key: &str| {
        let cls = if active == key { " class=\"on\"" } else { "" };
        format!("<a href=\"{href}\"{cls}>{label}</a>")
    };
    html.push_str(&item("/", "Dasbor", "dashboard"));
    html.push_str(&item("/po", "Purchase Order", "po"));
    if session.map(|s| s.can_write).unwrap_or(false) {
        html.push_str(&item("/upload", "Unggah", "upload"));
    }
    html.push_str("</nav>");

    html.push_str("<div class=\"who\">");
    match session {
        Some(s) => {
            let _ = write!(
                html,
                "<span class=\"name\">{}</span><span class=\"pill\">{}</span>\
                 <form method=\"post\" action=\"/logout\"><button class=\"link\" type=\"submit\">Keluar</button></form>",
                esc(&s.name),
                esc(&s.role_label)
            );
        }
        None => html.push_str("<a href=\"/login\">Masuk</a>"),
    }
    html.push_str("</div></div></header>\n<main class=\"wrap\">\n");
    html.push_str(body);
    html.push_str("\n</main>\n<footer class=\"wrap foot\">Sistem Administrasi Pengadaan · ekstraksi PO berbasis OCR &amp; LLM</footer>\n</body>\n</html>\n");
    html
}

/// Badge tingkat keyakinan: hijau / kuning / merah.
///
/// Ambang mengikuti aturan keputusan pipeline (E6): skor tinggi → terima otomatis,
/// sedang → perlu ditinjau, rendah → ragu.
pub fn confidence_badge(score: f64) -> String {
    let s = score.clamp(0.0, 1.0);
    let (cls, label) = if s >= 0.95 {
        ("badge ok", "keyakinan tinggi")
    } else if s >= 0.80 {
        ("badge warn", "perlu tinjau")
    } else {
        ("badge bad", "keyakinan rendah")
    };
    format!(
        "<span class=\"{cls}\" title=\"skor {:.2}\">{label} {:.2}</span>",
        s, s
    )
}

/// Badge status dokumen PO.
pub fn status_badge(status: &str) -> String {
    let (cls, label) = match status {
        "draft" => ("badge", "draf"),
        "extracted" => ("badge", "terekstrak"),
        "needs_review" => ("badge warn", "perlu ditinjau"),
        "auto_accepted" => ("badge ok", "diterima otomatis"),
        "approved" => ("badge ok", "disetujui"),
        "rejected" => ("badge bad", "ditolak"),
        other => ("badge", other),
    };
    format!(
        "<span class=\"{cls}\" data-status=\"{}\">{}</span>",
        esc(status),
        esc(label)
    )
}

/// Badge prioritas dokumen.
///
/// Sengaja memakai teks, bukan hanya warna: dokumen mendesak harus tetap terbedakan saat
/// dicetak hitam-putih atau dibaca oleh pengguna dengan buta warna. Atribut `data-priority`
/// dipakai uji e2e untuk memeriksa urutan antrean tanpa bergantung pada CSS.
pub fn priority_badge(priority: &str) -> String {
    match priority {
        "urgent" => "<span class=\"badge danger\" data-priority=\"urgent\">mendesak</span>".into(),
        "normal" => "<span class=\"badge\" data-priority=\"normal\">normal</span>".into(),
        other => format!(
            "<span class=\"badge\" data-priority=\"{}\">{}</span>",
            esc(other),
            esc(other)
        ),
    }
}

/// Halaman galat sederhana.
pub fn error_page(
    status_code: u16,
    title: &str,
    detail: &str,
    session: Option<&SessionView>,
) -> String {
    let body = format!(
        "<section class=\"card error\"><h1>{}</h1><p>{}</p>\
         <p><code>HTTP {}</code></p><p><a href=\"/\">Kembali ke dasbor</a></p></section>",
        esc(title),
        esc(detail),
        status_code
    );
    layout("Galat", session, "", &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_menutup_semua_karakter_berbahaya() {
        assert_eq!(esc("<script>"), "&lt;script&gt;");
        assert_eq!(esc("a & b"), "a &amp; b");
        assert_eq!(esc("\"x\""), "&quot;x&quot;");
        assert_eq!(esc("'y'"), "&#39;y&#39;");
        // Teks aman tidak berubah
        assert_eq!(esc("PT Maju Jaya 2026"), "PT Maju Jaya 2026");
    }

    #[test]
    fn escape_tidak_dapat_dilewati_untuk_serangan_umum() {
        let jahat = "<img src=x onerror=alert(1)>";
        let hasil = esc(jahat);
        assert!(!hasil.contains('<'));
        assert!(!hasil.contains('>'));
        assert!(hasil.contains("&lt;img"));
    }

    #[test]
    fn badge_keyakinan_mengikuti_ambang() {
        assert!(confidence_badge(1.0).contains("badge ok"));
        assert!(confidence_badge(0.95).contains("badge ok"));
        assert!(confidence_badge(0.94).contains("badge warn"));
        assert!(confidence_badge(0.80).contains("badge warn"));
        assert!(confidence_badge(0.79).contains("badge bad"));
        assert!(confidence_badge(0.0).contains("badge bad"));
    }

    #[test]
    fn badge_keyakinan_merapikan_skor_di_luar_rentang() {
        assert!(confidence_badge(1.5).contains("1.00"));
        assert!(confidence_badge(-3.0).contains("0.00"));
    }

    #[test]
    fn badge_status_untuk_semua_status_po() {
        for s in [
            "draft",
            "extracted",
            "needs_review",
            "auto_accepted",
            "approved",
            "rejected",
        ] {
            let b = status_badge(s);
            assert!(b.contains("badge"), "status {s} harus punya badge");
            assert!(
                b.contains(&format!("data-status=\"{s}\"")),
                "status {s} hilang"
            );
        }
        // status tak dikenal tetap ditampilkan, bukan panik
        assert!(status_badge("entah").contains("entah"));
    }

    #[test]
    fn badge_prioritas_selalu_memuat_teks_dan_atribut() {
        let mendesak = priority_badge("urgent");
        assert!(mendesak.contains("data-priority=\"urgent\""));
        assert!(mendesak.contains("mendesak"));
        // Teks harus ada: warna saja tidak terbaca saat dicetak hitam-putih.
        assert!(!mendesak.contains("badge danger\"></span>"));

        assert!(priority_badge("normal").contains("data-priority=\"normal\""));
        // Nilai tak dikenal tetap ditampilkan, tidak panik dan tidak disembunyikan.
        assert!(priority_badge("entah").contains("entah"));
    }

    #[test]
    fn layout_memuat_judul_ter_escape_dan_navigasi() {
        let html = layout("Dasbor", None, "dashboard", "<p>isi</p>");
        assert!(html.contains("<title>Dasbor · PO Extractor</title>"));
        assert!(html.contains("<p>isi</p>"));
        assert!(html.contains("href=\"/po\""));
        assert!(html.contains("href=\"/login\""));
        // menu unggah disembunyikan untuk tamu
        assert!(!html.contains("href=\"/upload\""));
    }

    #[test]
    fn layout_menyembunyikan_menu_unggah_dari_pimpinan() {
        let pimpinan = SessionView {
            name: "Pimpinan".into(),
            role_label: "Pimpinan".into(),
            can_write: false,
            is_admin: false,
        };
        let html = layout("PO", Some(&pimpinan), "po", "");
        assert!(!html.contains("href=\"/upload\""));
        assert!(html.contains("Keluar"));
    }

    #[test]
    fn layout_judul_dengan_tag_tidak_bocor() {
        let html = layout("<script>x</script>", None, "", "");
        assert!(!html.contains("<script>x</script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn error_page_memuat_kode_status() {
        let html = error_page(404, "Tidak ditemukan", "PO tidak ada", None);
        assert!(html.contains("HTTP 404"));
        assert!(html.contains("Tidak ditemukan"));
    }
}
