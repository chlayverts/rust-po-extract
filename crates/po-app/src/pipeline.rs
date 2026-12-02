//! Orkestrasi ekstraksi: berkas → teks → JSON → domain → validasi → skor → simpan.
//!
//! Modul ini adalah "lem" sistem dan sengaja memisahkan dua hal:
//!
//! - [`analyze`] — **fungsi murni** yang menerima teks OCR + provider LLM dan
//!   mengembalikan [`Analysis`]. Dipakai oleh CLI *dan* biner evaluasi, tanpa database.
//! - [`run_job`] — membungkusnya untuk pemakaian aplikasi: baca berkas, OCR, simpan
//!   job + field + audit ke database.
//!
//! Pemisahan ini membuat evaluasi BAB 5 tidak perlu database, dan pengujian pipeline
//! tidak perlu berkas sungguhan.

use std::path::Path;
use std::time::Instant;

use chrono::NaiveDate;
use po_core::confidence::{
    document_score, score_field, Decision, FieldScore, FieldSignals, Thresholds,
};
use po_core::schema::{parse_llm_json, NormalizedPo, RawExtraction};
use po_core::validate::{validate, Finding, Severity, ValidationContext, ValidationSummary};
use po_llm::{ExtractionOutput, LlmProvider};

/// Hasil lengkap satu dokumen, siap disimpan atau dievaluasi.
#[derive(Debug, Clone)]
pub struct Analysis {
    pub raws: RawExtraction,
    pub po: NormalizedPo,
    pub findings: Vec<Finding>,
    pub summary: ValidationSummary,
    /// Skor per field (`field_path`, skor) — termasuk field item.
    pub field_scores: Vec<(String, FieldScore)>,
    /// Skor keseluruhan dokumen (rata-rata tertimbang field kritis).
    pub overall_score: f64,
    /// Keputusan akhir untuk dokumen.
    pub decision: Decision,
    /// Statistik pemanggilan LLM (untuk audit & analisis biaya).
    pub llm: LlmRunInfo,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // `truncated` dipakai antarmuka pada Fase C; dicatat sekarang agar tidak hilang
pub struct LlmRunInfo {
    pub provider: String,
    pub model: String,
    pub tokens_used: Option<i64>,
    pub latency_ms: i64,
    pub truncated: bool,
}

impl Analysis {
    /// Status job yang sesuai dengan hasil analisis.
    ///
    /// Aturan: **(1)** temuan kritis → `needs_review`; **(2)** skor dokumen ≥ ambang →
    /// `auto_accepted`; **(3)** selain itu `needs_review`. Tidak pernah langsung
    /// `approved`: persetujuan adalah tindakan manusia (human-in-the-loop).
    pub fn status(&self) -> &'static str {
        if self.summary.is_blocking() {
            "needs_review"
        } else if self.decision == Decision::AutoAccept {
            "auto_accepted"
        } else {
            "needs_review"
        }
    }

    pub fn is_auto_accepted(&self) -> bool {
        self.status() == "auto_accepted"
    }

    /// Field yang wajib dicek operator (kritis atau keputusan Reject/Review).
    pub fn fields_needing_review(&self) -> Vec<&(String, FieldScore)> {
        self.field_scores
            .iter()
            .filter(|(_, s)| s.decision != Decision::AutoAccept)
            .collect()
    }
}

/// Analisis dari teks OCR — tanpa database, tanpa berkas.
///
/// Dipakai oleh unit test dan (rencananya) oleh handler HTTP pada Fase C. Pipeline CLI
/// memakai [`analyze_output`] langsung agar keluaran mentah LLM dapat disimpan lebih dulu.
///
/// `ctx` membawa tanggal acuan dan nomor PO yang sudah ada (untuk aturan V8); pemanggil
/// menyediakannya agar fungsi ini tetap deterministik dan mudah diuji.
#[allow(dead_code)]
pub async fn analyze(
    ocr_text: &str,
    provider: &dyn LlmProvider,
    thresholds: Thresholds,
    ctx: &ValidationContext,
    ocr_confidence: Option<f32>,
) -> Result<Analysis, PipelineError> {
    let output: ExtractionOutput = provider
        .extract(ocr_text)
        .await
        .map_err(|e| PipelineError::Llm(e.to_string()))?;

    analyze_output(&output, ocr_confidence, thresholds, ctx)
}

/// Bagian setelah LLM: parse → normalisasi → validasi → skor.
///
/// Dipisah agar biner evaluasi dapat memberi masukan `ExtractionOutput` palsu
/// (mis. hasil yang disimpan dari percobaan sebelumnya) tanpa memanggil model lagi.
pub fn analyze_output(
    output: &ExtractionOutput,
    ocr_confidence: Option<f32>,
    thresholds: Thresholds,
    ctx: &ValidationContext,
) -> Result<Analysis, PipelineError> {
    let raws = parse_llm_json(&output.raw).map_err(|e| PipelineError::InvalidJson {
        message: e.to_string(),
        raw: truncate_for_log(&output.raw, 400),
    })?;

    let po = raws.normalize();
    let findings = validate(&po, ctx);
    let summary = ValidationSummary::from_findings(&findings);

    let field_scores = score_all(&po, &findings, ocr_confidence, thresholds);
    let overall = document_score(
        &field_scores
            .iter()
            .map(|(path, s)| (path.as_str(), s.clone()))
            .collect::<Vec<_>>(),
    );

    let decision = if summary.is_blocking() {
        Decision::Reject
    } else if overall >= thresholds.auto_accept {
        Decision::AutoAccept
    } else if overall < thresholds.reject {
        Decision::Reject
    } else {
        Decision::Review
    };

    Ok(Analysis {
        raws,
        po,
        findings,
        summary,
        field_scores,
        overall_score: overall,
        decision,
        llm: LlmRunInfo {
            provider: output.provider.clone(),
            model: output.model.clone(),
            tokens_used: output.tokens_used,
            latency_ms: output.latency_ms,
            truncated: output.truncated(),
        },
    })
}

/// Hitung skor untuk semua field yang bermakna.
///
/// Sinyal yang tersedia per field berbeda-beda, dan itu jujur:
/// - `ocr` — sama untuk seluruh dokumen (Tesseract memberi keyakinan per kata, bukan per
///   field ekstraksi); di lapisan ini dipakai rata-rata halaman.
/// - `valid` — dari temuan validasi yang menunjuk field tersebut.
/// - `format` — 1.0 bila sudah baku, 0.5 bila akan dinormalisasi, 0.0 bila kosong.
/// - `agree` — 0.5 untuk semua field (belum ada pembanding independen). Diisi lebih tinggi
///   bila di masa depan ada verifikasi silang (mis. regex vs LLM).
fn score_all(
    po: &NormalizedPo,
    findings: &[Finding],
    ocr_confidence: Option<f32>,
    thresholds: Thresholds,
) -> Vec<(String, FieldScore)> {
    let ocr = ocr_confidence.map(|c| c as f64).unwrap_or(0.8);

    // Temuan terburuk untuk sebuah jalur field (termasuk field turunannya).
    let worst_for = |path: &str| -> Option<Severity> {
        let mut worst = None;
        for f in findings {
            let matches = f.field == path || f.field.starts_with(&format!("{path}."));
            if !matches {
                continue;
            }
            match (worst, f.severity) {
                (_, Severity::Critical) => worst = Some(Severity::Critical),
                (None, Severity::Warning) => worst = Some(Severity::Warning),
                (w, _) => worst = w,
            }
        }
        worst
    };

    // Fungsi lokal (bukan closure) agar tidak meminjam `out` sepanjang blok.
    fn make(
        path: String,
        present: bool,
        ocr: f64,
        worst: Option<Severity>,
        thresholds: Thresholds,
    ) -> (String, FieldScore) {
        let signals = FieldSignals {
            ocr,
            valid: po_core::confidence::valid_signal(worst),
            format: if present { 1.0 } else { 0.0 },
            agree: 0.5,
        };
        let score = score_field(signals, thresholds);
        (path, score)
    }

    let mut out: Vec<(String, FieldScore)> = Vec::new();

    out.push(make(
        "po_number".into(),
        po.po_number.is_some(),
        ocr,
        worst_for("po_number"),
        thresholds,
    ));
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
        po.supplier
            .as_ref()
            .and_then(|s| s.npwp.as_ref())
            .is_some(),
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

fn truncate_for_log(s: &str, limit: usize) -> String {
    let c: String = s.chars().take(limit).collect();
    if s.chars().count() > limit {
        format!("{c}…")
    } else {
        c
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error("gagal membaca berkas: {0}")]
    Read(String),

    #[error("OCR gagal: {0}")]
    Ocr(String),

    #[error("teks OCR terlalu pendek ({chars} karakter); kemungkinan dokumen buram atau terpotong")]
    OcrTooShort { chars: usize },

    #[error("LLM gagal: {0}")]
    Llm(String),

    #[error("jawaban LLM bukan JSON yang dapat dipakai: {message} (awal: {raw})")]
    InvalidJson { message: String, raw: String },

    #[error("kesalahan database: {0}")]
    Db(#[from] po_db::DbError),

    #[error("kesalahan I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Hasil eksekusi satu job (dipakai CLI `extract`).
#[derive(Debug, Clone)]
pub struct JobOutcome {
    pub job_id: i64,
    pub status: &'static str,
    pub overall_score: f64,
    pub critical_findings: usize,
    pub warnings: usize,
    pub fields: usize,
    pub decision: Decision,
    pub po_id: Option<i64>,
    pub elapsed_ms: u128,
}

/// Jalankan satu job ekstraksi terhadap berkas dan simpan hasilnya ke database.
///
/// Langkahnya mengikuti alur di `docs/02` §2 dan setiap perpindahan status dicatat,
/// sehingga operator dapat melihat job "macet" di tahap mana.
pub async fn run_job(
    pool: &sqlx::SqlitePool,
    file: &Path,
    ocr: &dyn po_ocr::OcrEngine,
    llm: &dyn LlmProvider,
    thresholds: Thresholds,
    today: NaiveDate,
) -> Result<JobOutcome, PipelineError> {
    let started = Instant::now();

    // 1. Baca berkas + hash (deteksi duplikat di kemudian hari)
    let bytes = std::fs::read(file).map_err(|e| PipelineError::Read(format!("{}: {e}", file.display())))?;
    let sha = sha256_hex(&bytes);
    let job_id = po_db::repo::create_job(
        pool,
        file.file_name().and_then(|n| n.to_str()).unwrap_or("berkas"),
        &file.display().to_string(),
        &sha,
        bytes.len() as i64,
    )
    .await?;

    // 2. OCR (atau text layer PDF / mock)
    let (ocr_text, ocr_conf) = match run_ocr(file, ocr).await {
        Ok(v) => v,
        Err(e) => {
            let msg = e.to_string();
            po_db::repo::finish_job(pool, job_id, "failed", None, None, Some(&msg)).await?;
            return Err(PipelineError::Ocr(msg));
        }
    };

    po_db::repo::set_job_ocr(pool, job_id, ocr.name(), &ocr_text).await?;

    let text_len = ocr_text.trim().chars().count();
    if text_len < po_ocr::MIN_USABLE_CHARS {
        po_db::repo::finish_job(
            pool,
            job_id,
            "failed",
            None,
            None,
            Some("teks OCR terlalu pendek"),
        )
        .await?;
        return Err(PipelineError::OcrTooShort { chars: text_len });
    }

    // 3. Panggil LLM satu kali, simpan keluaran mentahnya, lalu analisis.
    //    Keluaran mentah WAJIB disimpan: tanpa itu, job tidak dapat diaudit ulang
    //    ketika model atau prompt diperbaiki (kebutuhan BAB 5).
    let output = match llm.extract(&ocr_text).await {
        Ok(o) => o,
        Err(e) => {
            let msg = e.to_string();
            po_db::repo::finish_job(pool, job_id, "failed", None, None, Some(&msg)).await?;
            return Err(PipelineError::Llm(msg));
        }
    };

    po_db::repo::set_job_llm(
        pool,
        job_id,
        &output.provider,
        &output.model,
        "v2",
        &output.raw,
        output.tokens_used,
        output.latency_ms,
    )
    .await?;

    // 4. Normalisasi → validasi → skor
    let ctx = ValidationContext::new(today);
    let analysis = match analyze_output(&output, ocr_conf, thresholds, &ctx) {
        Ok(a) => a,
        Err(e) => {
            let msg = e.to_string();
            po_db::repo::finish_job(pool, job_id, "failed", None, None, Some(&msg)).await?;
            return Err(e);
        }
    };

    // 5. Simpan skor per field
    let rows: Vec<(String, Option<String>, Option<String>, f64, Vec<String>)> = analysis
        .field_scores
        .iter()
        .map(|(path, score)| {
            let flags: Vec<String> = analysis
                .findings
                .iter()
                .filter(|f| f.field == *path)
                .map(|f| f.code.to_string())
                .collect();
            (
                path.clone(),
                None,
                None,
                score.score,
                flags,
            )
        })
        .collect();
    po_db::repo::insert_fields(pool, job_id, &rows).await?;

    // 6. Simpan PO hanya bila lolos (auto_accepted). Selain itu, operator yang menyimpan
    //    setelah koreksi — sesuai prinsip human-in-the-loop. Nomor PO duplikat (V8) tidak
    //    mungkin lolos di sini karena `summary.is_blocking()` sudah menahan lebih dulu.
    let mut po_id = None;
    if analysis.is_auto_accepted() {
        if let Some(new_po) = analysis_to_new_po(&analysis, None, None) {
            match po_db::repo::insert_po(pool, &new_po).await {
                Ok(id) => po_id = Some(id),
                Err(po_db::DbError::Constraint(msg)) => {
                    // Nomor PO sudah ada: bukan error sistem, tetapi kondisi yang harus
                    // dilihat operator (aturan V8). Job tetap needs_review.
                    tracing::warn!(%msg, "PO duplikat; job ditandai needs_review");
                }
                Err(e) => return Err(PipelineError::Db(e)),
            }
        }
    }

    let status = if po_id.is_some() {
        "auto_accepted"
    } else {
        "needs_review"
    };

    po_db::repo::finish_job(
        pool,
        job_id,
        status,
        Some(analysis.overall_score),
        po_id,
        None,
    )
    .await?;

    Ok(JobOutcome {
        job_id,
        status,
        overall_score: analysis.overall_score,
        critical_findings: analysis.summary.critical,
        warnings: analysis.summary.warnings,
        fields: analysis.field_scores.len(),
        decision: analysis.decision,
        po_id,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

/// Ubah [`Analysis`] menjadi data siap simpan (`NewPurchaseOrder`).
///
/// Mengembalikan `None` bila data minimum tidak ada (tanggal tidak terbaca) — lebih baik
/// tidak menyimpan daripada menyimpan PO tanpa tanggal yang valid.
pub fn analysis_to_new_po(
    analysis: &Analysis,
    supplier_id: Option<i64>,
    created_by: Option<i64>,
) -> Option<po_db::models::NewPurchaseOrder> {
    let po = &analysis.po;
    let po_date = po.po_date?;
    let po_number = po.po_number.clone()?;

    Some(po_db::models::NewPurchaseOrder {
        po_number,
        po_date,
        supplier_id,
        buyer_name: po.buyer.as_ref().map(|b| b.name.clone()),
        buyer_npwp: po.buyer.as_ref().and_then(|b| b.npwp.clone()),
        subtotal: po.subtotal_or_zero().as_i64(),
        tax_rate: po.tax_rate.unwrap_or(0.11),
        tax_amount: po.tax_or_zero().as_i64(),
        shipping: po.shipping_or_zero().as_i64(),
        discount: po.discount_or_zero().as_i64(),
        total_amount: po.total_or_zero().as_i64(),
        currency: po.currency.clone(),
        payment_terms: po.payment_terms.clone(),
        delivery_date: po.delivery_date,
        notes: po.notes.clone(),
        status: analysis.status().to_string(),
        created_by,
        items: po
            .items
            .iter()
            .map(|i| po_db::models::NewPoItem {
                line_no: i.line_no,
                description: i.description.clone(),
                qty: i.qty.unwrap_or(0.0),
                unit: i.unit.clone(),
                unit_price: i.unit_price.unwrap_or_default().as_i64(),
                line_total: i.effective_line_total().as_i64(),
            })
            .collect(),
    })
}

/// Ambil teks dari berkas apa pun: PDF (text layer → langsung, scan → rasterisasi + OCR)
/// atau gambar (OCR langsung).
pub async fn run_ocr(
    file: &Path,
    engine: &dyn po_ocr::OcrEngine,
) -> Result<(String, Option<f32>), PipelineError> {
    if po_ocr::is_pdf(file) {
        match po_ocr::pdf::inspect(file).await {
            Ok(po_ocr::pdf::PdfContent::TextLayer { text, .. }) => {
                // PDF digital: tidak perlu OCR sama sekali. Keyakinan 1.0 karena teks
                // berasal langsung dari berkas, bukan dari pengenalan karakter.
                return Ok((text, Some(1.0)));
            }
            Ok(po_ocr::pdf::PdfContent::NeedsOcr { .. }) => {
                let out_dir = std::env::temp_dir().join(format!(
                    "po-raster-{}",
                    std::process::id()
                ));
                let pages = po_ocr::pdf::rasterize(file, &out_dir, 300)
                    .await
                    .map_err(|e| PipelineError::Ocr(e.to_string()))?;

                let mut texts = Vec::with_capacity(pages.len());
                let mut confs = Vec::with_capacity(pages.len());
                for page in &pages {
                    let r = engine
                        .recognize(page)
                        .await
                        .map_err(|e| PipelineError::Ocr(e.to_string()))?;
                    texts.push(r.text);
                    if let Some(c) = r.mean_confidence {
                        confs.push(c);
                    }
                }
                let _ = std::fs::remove_dir_all(&out_dir);
                let mean = if confs.is_empty() {
                    None
                } else {
                    Some(confs.iter().sum::<f32>() / confs.len() as f32)
                };
                return Ok((texts.join("\n\n"), mean));
            }
            Err(po_ocr::pdf::PdfError::ToolMissing { .. }) => {
                // Poppler tidak ada: beri pesan yang jelas, jangan mengarang teks.
                return Err(PipelineError::Ocr(
                    po_ocr::pdf::POPPLER_HINT.to_string(),
                ));
            }
            Err(e) => return Err(PipelineError::Ocr(e.to_string())),
        }
    }

    let r = engine
        .recognize(file)
        .await
        .map_err(|e| PipelineError::Ocr(e.to_string()))?;
    Ok((r.text, r.mean_confidence))
}

/// SHA-256 heksadesimal.
///
/// Implementasi sendiri (bukan crate baru) karena hanya dipakai untuk deteksi duplikat
/// berkas, dan menambah satu dependensi kriptografi untuk kebutuhan sesederhana ini
/// tidak sepadan. Diuji terhadap vektor uji standar.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = h;
        for i in 0..64 {
            let s1 = a[4].rotate_right(6) ^ a[4].rotate_right(11) ^ a[4].rotate_right(25);
            let ch = (a[4] & a[5]) ^ (!a[4] & a[6]);
            let t1 = a[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a[0].rotate_right(2) ^ a[0].rotate_right(13) ^ a[0].rotate_right(22);
            let maj = (a[0] & a[1]) ^ (a[0] & a[2]) ^ (a[1] & a[2]);
            let t2 = s0.wrapping_add(maj);

            a[7] = a[6];
            a[6] = a[5];
            a[5] = a[4];
            a[4] = a[3].wrapping_add(t1);
            a[3] = a[2];
            a[2] = a[1];
            a[1] = a[0];
            a[0] = t1.wrapping_add(t2);
        }

        for (i, v) in a.iter().enumerate() {
            h[i] = h[i].wrapping_add(*v);
        }
    }

    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use po_llm::mock::MockProvider;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    }

    const SAMPLE: &str = "\
PURCHASE ORDER
No. PO : PO/2026/00123
Tanggal : 20 November 2026
Kepada : PT Sinar Abadi Teknik
NPWP: 01.234.567.8-012.000
No Deskripsi Qty Satuan Harga Satuan Jumlah
1 Kabel NYM 2x1.5 mm 100 meter 12.500 1.250.000
2 MCB 10A Schneider 12 pcs 85.000 1.020.000
Subtotal 2.270.000
PPN 11% 249.700
TOTAL Rp 2.519.700";

    #[test]
    fn sha256_vektor_uji_standar() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
    }

    #[test]
    fn sha256_berbeda_untuk_input_berbeda() {
        assert_ne!(sha256_hex(b"a"), sha256_hex(b"b"));
        // panjang 55 dan 64 menguji padding (batas blok)
        assert_eq!(sha256_hex(&vec![b'x'; 55]).len(), 64);
        assert_eq!(sha256_hex(&vec![b'x'; 64]).len(), 64);
        assert_ne!(sha256_hex(&vec![b'x'; 55]), sha256_hex(&vec![b'x'; 64]));
    }

    #[tokio::test]
    async fn analisis_po_valid_auto_accept() {
        let provider = MockProvider::deterministic();
        let a = analyze(
            SAMPLE,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            Some(0.95),
        )
        .await
        .unwrap();

        assert_eq!(a.po.po_number.as_deref(), Some("PO/2026/00123"));
        assert_eq!(a.findings.iter().filter(|f| f.severity.is_critical()).count(), 0);
        assert!(a.overall_score > 0.8, "skor: {}", a.overall_score);
        assert_eq!(a.status(), "auto_accepted");
        assert!(a.is_auto_accepted());
    }

    #[tokio::test]
    async fn total_salah_menghasilkan_needs_review() {
        // Hapus baris TOTAL agar total tidak terbaca → V7 kritis
        let tanpa_total = SAMPLE.replace("TOTAL Rp 2.519.700", "");
        let provider = MockProvider::deterministic();
        let a = analyze(
            &tanpa_total,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            Some(0.95),
        )
        .await
        .unwrap();

        assert!(a.summary.is_blocking(), "harus ada temuan kritis");
        assert_eq!(a.status(), "needs_review");
        assert_eq!(a.decision, Decision::Reject);
    }

    #[tokio::test]
    async fn duplikat_nomor_po_terdeteksi_v8() {
        let provider = MockProvider::deterministic();
        let ctx = ValidationContext::new(today())
            .with_existing_po_number(Some("PO/2026/00123".into()));
        let a = analyze(SAMPLE, &provider, Thresholds::default(), &ctx, Some(0.95))
            .await
            .unwrap();
        assert!(a.findings.iter().any(|f| f.code == "V8"));
        assert_eq!(a.status(), "needs_review");
    }

    #[tokio::test]
    async fn field_scores_mencakup_field_kritis_dan_item() {
        let provider = MockProvider::deterministic();
        let a = analyze(SAMPLE, &provider, Thresholds::default(), &ValidationContext::new(today()), None)
            .await
            .unwrap();
        let paths: Vec<&str> = a.field_scores.iter().map(|(p, _)| p.as_str()).collect();
        for wajib in [
            "po_number",
            "po_date",
            "supplier.name",
            "subtotal",
            "tax_amount",
            "total_amount",
            "items[0].unit_price",
            "items[1].line_total",
        ] {
            assert!(paths.contains(&wajib), "tidak ada skor untuk {wajib}");
        }
    }

    #[tokio::test]
    async fn ocr_buruk_menurunkan_skor_tapi_tidak_selalu_gagal() {
        let provider = MockProvider::deterministic();
        let baik = analyze(SAMPLE, &provider, Thresholds::default(), &ValidationContext::new(today()), Some(0.99))
            .await
            .unwrap();
        let buruk = analyze(SAMPLE, &provider, Thresholds::default(), &ValidationContext::new(today()), Some(0.3))
            .await
            .unwrap();
        assert!(buruk.overall_score < baik.overall_score);
    }

    #[test]
    fn jawaban_bukan_json_menghasilkan_error_jelas() {
        let output = po_llm::ExtractionOutput {
            raw: "ini bukan json".into(),
            model: "m".into(),
            provider: "p".into(),
            tokens_used: None,
            latency_ms: 1,
            finish_reason: None,
        };
        let err = analyze_output(&output, None, Thresholds::default(), &ValidationContext::new(today()))
            .unwrap_err();
        assert!(matches!(err, PipelineError::InvalidJson { .. }));
        assert!(err.to_string().contains("bukan JSON"));
    }

    #[test]
    fn jawaban_json_minimal_tetap_diproses() {
        let output = po_llm::ExtractionOutput {
            raw: "{\"po_number\": \"PO/2026/00001\"}".into(),
            model: "m".into(),
            provider: "p".into(),
            tokens_used: None,
            latency_ms: 1,
            finish_reason: None,
        };
        let a = analyze_output(&output, None, Thresholds::default(), &ValidationContext::new(today()))
            .unwrap();
        // banyak field kosong → temuan kritis → needs_review, bukan panic
        assert_eq!(a.status(), "needs_review");
        assert!(a.summary.critical > 0);
    }

    #[tokio::test]
    async fn konversi_ke_new_po() {
        let provider = MockProvider::deterministic();
        let a = analyze(SAMPLE, &provider, Thresholds::default(), &ValidationContext::new(today()), Some(0.95))
            .await
            .unwrap();
        let new_po = analysis_to_new_po(&a, Some(1), Some(2)).expect("harus bisa dikonversi");
        assert_eq!(new_po.po_number, "PO/2026/00123");
        assert_eq!(new_po.subtotal, 2_270_000);
        assert_eq!(new_po.total_amount, 2_519_700);
        assert_eq!(new_po.items.len(), 2);
        assert_eq!(new_po.items[0].line_total, 1_250_000);
        assert_eq!(new_po.items[0].unit.as_deref(), Some("meter"));
        assert_eq!(new_po.supplier_id, Some(1));
    }

    #[tokio::test]
    async fn konversi_gagal_bila_tanggal_tidak_ada() {
        let output = po_llm::ExtractionOutput {
            raw: "{\"po_number\": \"PO/2026/1\", \"total_amount\": 1000}".into(),
            model: "m".into(),
            provider: "p".into(),
            tokens_used: None,
            latency_ms: 1,
            finish_reason: None,
        };
        let a = analyze_output(&output, None, Thresholds::default(), &ValidationContext::new(today()))
            .unwrap();
        assert!(analysis_to_new_po(&a, None, None).is_none());
    }
}
