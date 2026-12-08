//! Skoring kepercayaan per field dan keputusan otomatis.
//!
//! **Penting untuk metodologi:** skor ini TIDAK diambil dari LLM. LLM tidak terkalibrasi
//! dan cenderung terlalu yakin pada nilai yang salah. Skor dihitung dari empat sinyal
//! yang bisa diaudit:
//!
//! | Sinyal | Bobot | Sumber |
//! |---|---|---|
//! | `ocr` | 0,40 | rata-rata word confidence Tesseract pada area nilai |
//! | `valid` | 0,30 | hasil aturan V1–V8 terkait field tersebut |
//! | `format` | 0,20 | apakah nilai langsung cocok pola baku atau perlu normalisasi berat |
//! | `agree` | 0,10 | apakah LLM dan heuristik/regex independen memberi nilai yang sama |
//!
//! Bobot awal ini adalah hipotesis; BAB 5 (eksperimen E6) mengukur kalibrasinya —
//! berapa persen field berstatus *auto-accept* yang ternyata benar setelah dibandingkan
//! dengan ground truth.

use serde::{Deserialize, Serialize};

use crate::schema::NormalizedPo;
use crate::validate::{Finding, Severity};

/// Bobot dan ambang keputusan.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Thresholds {
    pub w_ocr: f64,
    pub w_valid: f64,
    pub w_format: f64,
    pub w_agree: f64,
    /// Skor ≥ ini → otomatis diterima.
    pub auto_accept: f64,
    /// Skor < ini → wajib dikoreksi.
    pub reject: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            w_ocr: 0.40,
            w_valid: 0.30,
            w_format: 0.20,
            w_agree: 0.10,
            auto_accept: 0.85,
            reject: 0.60,
        }
    }
}

/// Sinyal mentah untuk satu field. Semua nilai 0.0–1.0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FieldSignals {
    /// Rata-rata confidence OCR (0–1) pada kotak pembatas nilai.
    pub ocr: f64,
    /// 1.0 lolos semua aturan; 0.5 hanya peringatan; 0.0 ada temuan kritis.
    pub valid: f64,
    /// 1.0 sudah berbentuk baku; 0.5 perlu normalisasi; 0.0 tidak dikenali.
    pub format: f64,
    /// 1.0 dua sumber sepakat; 0.5 hanya satu sumber; 0.0 saling bertentangan.
    pub agree: f64,
}

impl FieldSignals {
    /// Field yang dibaca sempurna tanpa pembanding independen.
    pub fn ocr_only(ocr: f64) -> Self {
        FieldSignals {
            ocr,
            valid: 1.0,
            format: 0.5,
            agree: 0.5,
        }
    }

    fn clamp(self) -> Self {
        fn c(v: f64) -> f64 {
            if v.is_nan() {
                0.0
            } else {
                v.clamp(0.0, 1.0)
            }
        }
        FieldSignals {
            ocr: c(self.ocr),
            valid: c(self.valid),
            format: c(self.format),
            agree: c(self.agree),
        }
    }
}

/// Keputusan untuk satu field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Layak disimpan tanpa campur tangan manusia.
    AutoAccept,
    /// Ditampilkan untuk direview; boleh disimpan setelah dikonfirmasi.
    Review,
    /// Tidak boleh disimpan: wajib dikoreksi operator.
    Reject,
}

impl Decision {
    pub fn label(self) -> &'static str {
        match self {
            Decision::AutoAccept => "otomatis",
            Decision::Review => "perlu ditinjau",
            Decision::Reject => "wajib dikoreksi",
        }
    }

    /// Kelas CSS untuk badge di antarmuka (hijau / kuning / merah).
    pub fn css_class(self) -> &'static str {
        match self {
            Decision::AutoAccept => "badge ok",
            Decision::Review => "badge warn",
            Decision::Reject => "badge danger",
        }
    }
}

/// Hasil skoring lengkap, siap disimpan ke `extraction_fields`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldScore {
    pub score: f64,
    pub decision: Decision,
    pub signals: FieldSignals,
    /// Penjelasan singkat yang bisa ditampilkan ke operator (transparansi).
    pub reason: String,
}

/// Hitung skor satu field.
pub fn score_field(signals: FieldSignals, thresholds: Thresholds) -> FieldScore {
    let s = signals.clamp();
    let total_weight =
        thresholds.w_ocr + thresholds.w_valid + thresholds.w_format + thresholds.w_agree;
    let weighted = s.ocr * thresholds.w_ocr
        + s.valid * thresholds.w_valid
        + s.format * thresholds.w_format
        + s.agree * thresholds.w_agree;
    let score = if total_weight > 0.0 {
        weighted / total_weight
    } else {
        0.0
    };

    // Aturan keras yang mengalahkan skor: temuan kritis tidak boleh auto-accept,
    // sekalipun teksnya terbaca sempurna oleh OCR.
    let decision = if s.valid <= 0.0 {
        Decision::Reject
    } else if score >= thresholds.auto_accept {
        Decision::AutoAccept
    } else if score < thresholds.reject {
        Decision::Reject
    } else {
        Decision::Review
    };

    let reason = format!(
        "OCR {:.0}%, aturan {:.0}%, format {:.0}%, kesepakatan {:.0}%",
        s.ocr * 100.0,
        s.valid * 100.0,
        s.format * 100.0,
        s.agree * 100.0
    );

    FieldScore {
        score,
        decision,
        signals: s,
        reason,
    }
}

/// Terjemahkan tingkat keparahan temuan validasi menjadi sinyal `valid`.
pub fn valid_signal(worst: Option<Severity>) -> f64 {
    match worst {
        None => 1.0,
        Some(Severity::Warning) => 0.5,
        Some(Severity::Critical) => 0.0,
    }
}

/// Skor untuk **semua** field yang bermakna pada satu dokumen.
///
/// Ini satu-satunya implementasi; `po-app::pipeline` dan biner `eval` sama-sama memanggilnya.
/// Alasan pemindahan: sebelumnya `eval` menentukan auto-accept dengan aturan sendiri
/// (`total_amount` ada → auto-accept), sehingga eksperimen kalibrasi E6 mengukur aturan yang
/// tidak pernah dipakai sistem. Angka kalibrasi yang diukur dari aturan berbeda tidak berarti.
///
/// Sinyal yang tersedia per field memang tidak setara, dan itu jujur:
/// - `ocr` — satu nilai per dokumen (Tesseract memberi keyakinan per kata, bukan per field);
/// - `valid` — dari temuan validasi yang menunjuk field tersebut;
/// - `format` — 1.0 bila nilai terisi, 0.0 bila kosong (nilai yang dinormalisasi tetap 1.0
///   karena normalisasi berhasil — kegagalan normalisasi muncul sebagai `None`);
/// - `agree` — 0.5 tetap untuk semua field: belum ada pembanding independen.
pub fn score_document_fields(
    po: &NormalizedPo,
    findings: &[Finding],
    ocr_confidence: Option<f32>,
    thresholds: Thresholds,
) -> Vec<(String, FieldScore)> {
    // Tanpa keyakinan OCR (mis. PDF digital atau mesin mock) dipakai 0.8: cukup untuk lolos
    // bila validasi bersih, tetapi tidak cukup untuk mengklaim "sempurna".
    let ocr = ocr_confidence.map(|c| c as f64).unwrap_or(0.8);

    // Temuan terburuk untuk satu jalur field, termasuk turunannya (`items` mencakup `items[3]`).
    let worst_for = |path: &str| -> Option<Severity> {
        let mut worst: Option<Severity> = None;
        for f in findings {
            if f.field == path || f.field.starts_with(&format!("{path}.")) {
                worst = Some(match worst {
                    Some(prev) => prev.worst(f.severity),
                    None => f.severity,
                });
            }
        }
        worst
    };

    fn make(
        path: String,
        present: bool,
        ocr: f64,
        worst: Option<Severity>,
        thresholds: Thresholds,
    ) -> (String, FieldScore) {
        let signals = FieldSignals {
            ocr,
            valid: valid_signal(worst),
            format: if present { 1.0 } else { 0.0 },
            agree: 0.5,
        };
        let score = score_field(signals, thresholds);
        (path, score)
    }

    let mut out: Vec<(String, FieldScore)> = vec![make(
        "po_number".into(),
        po.po_number.is_some(),
        ocr,
        worst_for("po_number"),
        thresholds,
    )];
    out.push(make(
        "po_date".into(),
        po.po_date.is_some(),
        ocr,
        worst_for("po_date"),
        thresholds,
    ));
    out.push(make(
        "supplier.name".into(),
        po.supplier
            .as_ref()
            .map(|s| !s.name.is_empty())
            .unwrap_or(false),
        ocr,
        worst_for("supplier"),
        thresholds,
    ));
    out.push(make(
        "supplier.npwp".into(),
        po.supplier.as_ref().and_then(|s| s.npwp.as_ref()).is_some(),
        ocr,
        worst_for("supplier.npwp"),
        thresholds,
    ));
    out.push(make(
        "subtotal".into(),
        po.subtotal.is_some(),
        ocr,
        worst_for("subtotal"),
        thresholds,
    ));
    out.push(make(
        "tax_amount".into(),
        po.tax_amount.is_some(),
        ocr,
        worst_for("tax_amount"),
        thresholds,
    ));
    out.push(make(
        "total_amount".into(),
        po.total_amount.is_some(),
        ocr,
        worst_for("total_amount"),
        thresholds,
    ));
    out.push(make(
        "items.count".into(),
        !po.items.is_empty(),
        ocr,
        worst_for("items"),
        thresholds,
    ));

    for (idx, item) in po.items.iter().enumerate() {
        let prefix = format!("items[{idx}]");
        out.push(make(
            format!("{prefix}.description"),
            !item.description.is_empty(),
            ocr,
            worst_for(&prefix),
            thresholds,
        ));
        out.push(make(
            format!("{prefix}.qty"),
            item.qty.is_some(),
            ocr,
            worst_for(&format!("{prefix}.qty")),
            thresholds,
        ));
        out.push(make(
            format!("{prefix}.unit_price"),
            item.unit_price.is_some(),
            ocr,
            worst_for(&format!("{prefix}.unit_price")),
            thresholds,
        ));
        out.push(make(
            format!("{prefix}.line_total"),
            item.line_total.is_some(),
            ocr,
            worst_for(&format!("{prefix}.line_total")),
            thresholds,
        ));
    }

    out
}

/// Skor keseluruhan dokumen: rata-rata tertimbang field kritis.
///
/// Field kritis (bobot 3) adalah yang berdampak langsung pada uang dan identitas dokumen:
/// `po_number`, `po_date`, `subtotal`, `total_amount`, serta `line_total` tiap item.
/// Nilai ini dipakai untuk memutuskan status job (`auto_accepted` vs `needs_review`),
/// dan **bukan** untuk menggantikan keputusan per field.
pub fn document_score(fields: &[(&str, FieldScore)]) -> f64 {
    let mut weighted_sum = 0.0;
    let mut weight_sum = 0.0;
    for (path, fs) in fields {
        let w = if is_critical_field(path) { 3.0 } else { 1.0 };
        weighted_sum += fs.score * w;
        weight_sum += w;
    }
    if weight_sum == 0.0 {
        0.0
    } else {
        weighted_sum / weight_sum
    }
}

pub fn is_critical_field(path: &str) -> bool {
    matches!(
        path,
        "po_number" | "po_date" | "subtotal" | "total_amount" | "supplier.name"
    ) || path.ends_with(".line_total")
        || path.ends_with(".unit_price")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::Rupiah;

    #[test]
    fn field_sempurna_auto_accept() {
        let s = FieldSignals {
            ocr: 0.98,
            valid: 1.0,
            format: 1.0,
            agree: 1.0,
        };
        let r = score_field(s, Thresholds::default());
        assert!(r.score > 0.95, "skor = {}", r.score);
        assert_eq!(r.decision, Decision::AutoAccept);
    }

    #[test]
    fn ocr_buruk_tapi_aturan_lolos_masuk_review() {
        let s = FieldSignals {
            ocr: 0.45,
            valid: 1.0,
            format: 1.0,
            agree: 1.0,
        };
        let r = score_field(s, Thresholds::default());
        assert_eq!(r.decision, Decision::Review);
    }

    #[test]
    fn temuan_kritis_tidak_pernah_auto_accept() {
        // OCR sempurna, tapi aturan gagal → wajib koreksi.
        //
        // Dengan bobot baku (0,40/0,30/0,20/0,10), `valid = 0` memberi skor tertinggi
        // 0,70 — di atas ambang tolak (0,60), yang tanpa aturan keras akan berstatus
        // `Review`. Jadi yang diuji di sini: skor 0,70 tetap **Reject**, bukan Review.
        // (Angka 0,8 pada versi sebelumnya mustahil tercapai dengan bobot ini.)
        let s = FieldSignals {
            ocr: 1.0,
            valid: 0.0,
            format: 1.0,
            agree: 1.0,
        };
        let thresholds = Thresholds::default();
        let r = score_field(s, thresholds);
        assert_eq!(r.decision, Decision::Reject);
        assert!(
            r.score > thresholds.reject,
            "skor harus di atas ambang tolak agar aturan keras yang menolak: {}",
            r.score
        );
        assert!(r.score < thresholds.auto_accept);
    }

    #[test]
    fn sumber_bertentangan_menurunkan_skor() {
        let setuju = FieldSignals {
            ocr: 0.8,
            valid: 1.0,
            format: 1.0,
            agree: 1.0,
        };
        let tidak = FieldSignals {
            agree: 0.0,
            ..setuju
        };
        let a = score_field(setuju, Thresholds::default()).score;
        let b = score_field(tidak, Thresholds::default()).score;
        assert!(b < a);
        assert!(
            (a - b - 0.10).abs() < 1e-9,
            "selisih harus sebesar bobot agree"
        );
    }

    #[test]
    fn nilai_nan_dan_di_luar_rentang_di_clamp() {
        let s = FieldSignals {
            ocr: f64::NAN,
            valid: 5.0,
            format: -2.0,
            agree: 1.0,
        };
        let r = score_field(s, Thresholds::default());
        assert!((0.0..=1.0).contains(&r.score));
    }

    #[test]
    fn skor_dokumen_mencakup_field_kritis_dan_item() {
        use crate::schema::NormalizedItem;

        let mut po = NormalizedPo {
            po_number: Some("PO/2026/00001".into()),
            total_amount: Some(Rupiah(1_000_000)),
            ..NormalizedPo::default()
        };
        po.items.push(NormalizedItem {
            line_no: 1,
            description: "Kertas A4".into(),
            qty: Some(2.0),
            unit: Some("rim".into()),
            unit_price: Some(Rupiah(500_000)),
            line_total: Some(Rupiah(1_000_000)),
        });

        let thresholds = Thresholds::default();
        let scores = score_document_fields(&po, &[], Some(1.0), thresholds);
        let paths: Vec<&str> = scores.iter().map(|(p, _)| p.as_str()).collect();

        // Field yang wajib ada, termasuk field item yang dinamis.
        for wajib in [
            "po_number",
            "po_date",
            "subtotal",
            "total_amount",
            "items.count",
            "items[0].qty",
            "items[0].unit_price",
            "items[0].line_total",
        ] {
            assert!(paths.contains(&wajib), "field {wajib} hilang dari skor");
        }

        // Field yang kosong harus mendapat skor lebih rendah daripada yang terisi.
        let ambil = |name: &str| {
            scores
                .iter()
                .find(|(p, _)| p == name)
                .map(|(_, s)| s.score)
                .unwrap_or(0.0)
        };
        assert!(ambil("po_number") > ambil("po_date"));
    }

    #[test]
    fn temuan_kritis_menurunkan_skor_field_terkait() {
        let po = NormalizedPo {
            total_amount: Some(Rupiah(1_000_000)),
            ..NormalizedPo::default()
        };
        let thresholds = Thresholds::default();

        let tanpa = score_document_fields(&po, &[], Some(1.0), thresholds);
        // `code` bertipe `&'static str` — bukan String.
        let finding = Finding {
            code: "V5",
            field: "total_amount".into(),
            severity: Severity::Critical,
            message: "total tidak konsisten".into(),
        };
        let dengan = score_document_fields(&po, &[finding], Some(1.0), thresholds);

        let skor = |v: &[(String, FieldScore)], name: &str| {
            v.iter()
                .find(|(p, _)| p == name)
                .map(|(_, s)| s.score)
                .unwrap_or(0.0)
        };
        assert!(skor(&dengan, "total_amount") < skor(&tanpa, "total_amount"));
        // Keputusan per field juga harus ikut turun, bukan hanya angkanya.
        let d = dengan
            .iter()
            .find(|(p, _)| p == "total_amount")
            .map(|(_, s)| s.decision)
            .unwrap();
        assert_eq!(d, Decision::Reject);
    }

    #[test]
    fn valid_signal_dari_severity() {
        assert_eq!(valid_signal(None), 1.0);
        assert_eq!(valid_signal(Some(Severity::Warning)), 0.5);
        assert_eq!(valid_signal(Some(Severity::Critical)), 0.0);
    }

    #[test]
    fn skor_dokumen_memberi_bobot_pada_field_kritis() {
        let tinggi = score_field(
            FieldSignals {
                ocr: 1.0,
                valid: 1.0,
                format: 1.0,
                agree: 1.0,
            },
            Thresholds::default(),
        );
        let rendah = score_field(
            FieldSignals {
                ocr: 0.0,
                valid: 0.5,
                format: 0.0,
                agree: 0.0,
            },
            Thresholds::default(),
        );

        // total_amount kritis (bobot 3), notes tidak penting (bobot 1)
        let mut d1 = document_score(&[("total_amount", rendah.clone()), ("notes", tinggi.clone())]);
        let mut d2 = document_score(&[("total_amount", tinggi.clone()), ("notes", rendah.clone())]);
        assert!(d2 > d1);

        // dua field sama-sama non-kritis: skor berada di antaranya
        d1 = document_score(&[("notes", rendah.clone()), ("payment_terms", tinggi.clone())]);
        assert!(d1 > rendah.score && d1 < tinggi.score);
        d2 = document_score(&[]);
        assert_eq!(d2, 0.0);
    }

    #[test]
    fn klasifikasi_field_kritis() {
        assert!(is_critical_field("total_amount"));
        assert!(is_critical_field("items[3].line_total"));
        assert!(is_critical_field("supplier.name"));
        assert!(!is_critical_field("notes"));
        assert!(!is_critical_field("payment_terms"));
    }

    #[test]
    fn css_class_dan_label() {
        assert_eq!(Decision::AutoAccept.css_class(), "badge ok");
        assert_eq!(Decision::Review.css_class(), "badge warn");
        assert_eq!(Decision::Reject.css_class(), "badge danger");
        assert!(!Decision::Review.label().is_empty());
    }
}
