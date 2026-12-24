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
use po_core::confidence::{document_score, Decision, FieldScore, Thresholds};
use po_core::schema::{parse_llm_json, NormalizedPo, RawExtraction};
use po_core::validate::{validate, Finding, ValidationContext, ValidationSummary};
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
    /// Keputusan prioritas: label yang dinyatakan LLM vs label yang terbaca di dokumen.
    /// Disimpan di [`Analysis`] (bukan hanya di `po`) karena konflik antara keduanya
    /// hanya terlihat di sini — setelah dinormalisasi, `po.priority` sudah berupa satu nilai.
    pub priority: po_core::PriorityDecision,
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

    /// Prioritas efektif dokumen (selalu yang lebih mendesak bila ada konflik).
    pub fn priority(&self) -> po_core::Priority {
        self.priority.priority()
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

    analyze_output_with_text(&output, ocr_text, ocr_confidence, thresholds, ctx)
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
    analyze_output_with_text(output, "", ocr_confidence, thresholds, ctx)
}

/// Seperti [`analyze_output`], tetapi juga menafsirkan **teks dokumen** untuk prioritas.
///
/// Dipisah karena dua pemanggil butuh hal berbeda: biner evaluasi bekerja pada teks
/// sintetis dari ground truth (dan tetap ingin menguji jalur prioritas), sedangkan
/// pipeline aplikasi memegang teks OCR sungguhan. Versi lama fungsi ini tidak menerima
/// teks sama sekali; menambahkannya sebagai parameter wajib akan memaksa setiap uji
/// menyiapkan teks palsu yang tidak relevan dengan yang sedang diuji.
pub fn analyze_output_with_text(
    output: &ExtractionOutput,
    document_text: &str,
    ocr_confidence: Option<f32>,
    thresholds: Thresholds,
    ctx: &ValidationContext,
) -> Result<Analysis, PipelineError> {
    let raws = parse_llm_json(&output.raw).map_err(|e| PipelineError::InvalidJson {
        message: e.to_string(),
        raw: truncate_for_log(&output.raw, 400),
    })?;

    let po = raws.normalize();

    // Prioritas: gabungkan label dari JSON LLM dengan label yang benar-benar terbaca di
    // dokumen. Bila keduanya berbeda, `Analysis::priority` menyimpan konfliknya sehingga
    // halaman tinjauan bisa menampilkannya — bukan diam-diam memilih salah satu.
    let label_llm = raws.priority.as_deref().and_then(po_core::Priority::parse);
    let priority = po_core::priority::decide(label_llm, document_text);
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
        priority,
        llm: LlmRunInfo {
            provider: output.provider.clone(),
            model: output.model.clone(),
            tokens_used: output.tokens_used,
            latency_ms: output.latency_ms,
            truncated: output.truncated(),
        },
    })
}

/// Skor per field — delegasi ke satu implementasi di `po_core::confidence`.
///
/// Dulu fungsi ini tinggal di sini, dan biner `eval` membuat versi sederhananya sendiri
/// (`AutoAccept` bila `total_amount` ada). Akibatnya angka kalibrasi E6 diukur dari aturan
/// yang **berbeda** dari yang dipakai sistem — cacat yang tidak terlihat sampai dibandingkan
/// berdampingan. Sekarang hanya ada satu definisi.
fn score_all(
    po: &NormalizedPo,
    findings: &[Finding],
    ocr_confidence: Option<f32>,
    thresholds: Thresholds,
) -> Vec<(String, FieldScore)> {
    po_core::confidence::score_document_fields(po, findings, ocr_confidence, thresholds)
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

    /// Berkas ditolak pada pemeriksaan awal (E6) — sebelum OCR/LLM dipanggil.
    #[error("{code}: {message}")]
    Rejected { code: &'static str, message: String },

    #[error("OCR gagal: {0}")]
    Ocr(String),

    #[error(
        "teks OCR terlalu pendek ({chars} karakter); kemungkinan dokumen buram atau terpotong"
    )]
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
///
/// `prompt_version` adalah versi template prompt yang benar-benar dipakai pemanggil
/// (mis. `v1`/`v2` dari `--prompt`). Ia dicatat apa adanya ke
/// `extraction_jobs.prompt_version` agar eksperimen E2 dapat ditelusuri. Sebelumnya
/// nilai ini di-hardcode `"v2"` di sini sementara CLI memuat template lain tanpa
/// menyuntikkannya ke provider — baris database mengklaim prompt yang tidak pernah
/// dipakai, dan perbandingan E2 lewat CLI diam-diam mengukur prompt yang sama.
pub async fn run_job(
    pool: &sqlx::SqlitePool,
    file: &Path,
    ocr: &dyn po_ocr::OcrEngine,
    llm: &dyn LlmProvider,
    thresholds: Thresholds,
    today: NaiveDate,
    prompt_version: &str,
) -> Result<JobOutcome, PipelineError> {
    let started = Instant::now();

    // 1. Baca berkas + hash, lalu buat job **sebelum** pemeriksaan awal.
    //
    //    Urutan ini pernah terbalik, dan akibatnya halus: berkas yang ditolak E6
    //    (terenkripsi, terlalu besar, kosong) tidak pernah mendapat baris job, sedangkan
    //    `pending_uploads` mencari "lampiran tanpa job" — jadi berkas yang sama dipungut
    //    worker setiap 10 detik, selamanya, walau hasilnya tidak akan pernah berubah.
    //    Dengan job dicatat lebih dulu, penolakan pun punya jejak dan tidak diulang.
    let bytes =
        std::fs::read(file).map_err(|e| PipelineError::Read(format!("{}: {e}", file.display())))?;
    let sha = sha256_hex(&bytes);
    let job_id = po_db::repo::create_job(
        pool,
        file.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("berkas"),
        &file.display().to_string(),
        &sha,
        bytes.len() as i64,
    )
    .await?;

    // 2. Pemeriksaan awal (E6): tolak berkas kosong/terenkripsi/terlalu besar sebelum
    //    OCR dan LLM dipanggil, sehingga tidak ada biaya API.
    match po_core::robustness::precheck_path(file) {
        po_core::robustness::Precheck::Accepted { notes, .. } => {
            for n in notes {
                tracing::warn!(file = %file.display(), "{n}");
            }
        }
        po_core::robustness::Precheck::Rejected { code, message } => {
            tracing::warn!(file = %file.display(), code, "{message}");
            // Permanen: berkas yang sama akan ditolak lagi dengan kode yang sama.
            po_db::repo::finish_job_gagal(pool, job_id, &message, false).await?;
            return Err(PipelineError::Rejected { code, message });
        }
    }

    // 3. OCR (atau text layer PDF / mock)
    let (ocr_text, ocr_conf) = match run_ocr(file, ocr).await {
        Ok(v) => v,
        Err(e) => {
            let msg = e.to_string();
            // Penolakan E6 (mis. halaman berlebih) tidak akan berubah bila diulang;
            // galat OCR lain (berkas sedang tidak terbaca, engine kehabisan memori)
            // layak dicoba lagi otomatis dengan jeda.
            let boleh_ulang = !matches!(&e, PipelineError::Rejected { .. });
            po_db::repo::finish_job_gagal(pool, job_id, &msg, boleh_ulang).await?;
            // Varian asli dipertahankan: penolakan E6 (mis. halaman berlebih) bukan
            // kegagalan OCR, dan operator berhak melihat kode yang dapat ditindaklanjuti.
            return Err(e);
        }
    };

    po_db::repo::set_job_ocr(pool, job_id, ocr.name(), &ocr_text).await?;

    let text_len = ocr_text.trim().chars().count();
    if text_len < po_ocr::MIN_USABLE_CHARS {
        // Permanen: berkas yang sama akan menghasilkan teks yang sama pendeknya.
        po_db::repo::finish_job_gagal(pool, job_id, "teks OCR terlalu pendek", false).await?;
        tracing::warn!("{}", po_core::robustness::short_text_advice(text_len));
        return Err(PipelineError::OcrTooShort { chars: text_len });
    }

    // 4. Panggil LLM satu kali, simpan keluaran mentahnya, lalu analisis.
    //    Keluaran mentah WAJIB disimpan: tanpa itu, job tidak dapat diaudit ulang
    //    ketika model atau prompt diperbaiki (kebutuhan BAB 5).
    let output = match llm.extract(&ocr_text).await {
        Ok(o) => o,
        Err(e) => {
            let msg = e.to_string();
            // Hanya gangguan sesaat yang dijadwalkan ulang. Dulu semua galat LLM dianggap
            // transien, sehingga API key salah atau kuota habis dicoba ulang sampai batas
            // percobaan — worker sibuk untuk kegagalan yang pasti terulang.
            let boleh_ulang = e.boleh_ulang();
            po_db::repo::finish_job_gagal(pool, job_id, &msg, boleh_ulang).await?;
            return Err(PipelineError::Llm(msg));
        }
    };

    // Kaitkan job ke lampiran unggahan bila ada. Lihat `repo::link_job_attachment`.
    // `create_job` sudah memakai ulang lampiran dengan hash yang sama, tetapi bila berkas
    // yang sama pernah diunggah beberapa kali, pilih yang **paling lama** (id terkecil)
    // agar pratinjau menunjuk unggahan pertama, bukan salinan berikutnya.
    match po_db::repo::oldest_attachment_by_sha(pool, &sha).await {
        Ok(Some(att)) => {
            if let Err(e) = po_db::repo::link_job_attachment(pool, job_id, att).await {
                tracing::warn!(error = %e, "gagal mengaitkan job ke lampiran");
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "gagal mencari lampiran berdasarkan hash"),
    }

    po_db::repo::set_job_llm(
        pool,
        job_id,
        &output.provider,
        &output.model,
        prompt_version,
        &output.raw,
        output.tokens_used,
        output.latency_ms,
    )
    .await?;

    // 5. Normalisasi → validasi → skor
    //
    // Aturan V8 (duplikat nomor PO) butuh nomor yang sudah ada di database *sebelum*
    // validasi berjalan, karena temuannya memengaruhi skor dan keputusan. Dulu
    // `ctx` dibangun tanpa nomor itu sehingga V8 tidak pernah menyala di jalur
    // produksi; duplikat baru ketahuan dari constraint UNIQUE saat `insert_po`,
    // yang membuang PO tanpa temuan V8, tanpa penalti skor, dan tanpa alasan yang
    // terlihat operator. Nomor diintip dari JSON LLM di sini (parse kedua yang
    // murah) agar konteks validasi lengkap sejak awal.
    let existing_po_number = match parse_llm_json(&output.raw) {
        Ok(raws) => match raws.normalize().po_number {
            Some(n) => match po_db::repo::find_po_number(pool, &n).await {
                Ok(Some(_)) => Some(n),
                _ => None,
            },
            None => None,
        },
        Err(_) => None,
    };
    let ctx = ValidationContext::new(today).with_existing_po_number(existing_po_number);
    // Teks OCR ikut diberikan: label SEGERA biasanya hanya ada di teks, bukan di JSON
    // LLM. Tanpa teks, satu-satunya sumber prioritas adalah dugaan model — dan deteksi
    // yang tidak bisa dibandingkan dengan dokumen tidak layak dilaporkan di BAB 5.
    let analysis = match analyze_output_with_text(&output, &ocr_text, ocr_conf, thresholds, &ctx) {
        Ok(a) => a,
        Err(e) => {
            let msg = e.to_string();
            // Permanen: suhu 0 membuat model yang sama menghasilkan keluaran yang sama.
            // Mengulanginya hanya membakar biaya; yang perlu diperbaiki adalah prompt.
            po_db::repo::finish_job_gagal(pool, job_id, &msg, false).await?;
            return Err(e);
        }
    };

    // 6. Simpan skor per field
    let rows: Vec<po_db::repo::FieldScoreRow> = analysis
        .field_scores
        .iter()
        .map(|(path, score)| {
            let flags: Vec<String> = analysis
                .findings
                .iter()
                .filter(|f| f.field == *path)
                .map(|f| f.code.to_string())
                .collect();
            (path.clone(), None, None, score.score, flags)
        })
        .collect();
    po_db::repo::insert_fields(pool, job_id, &rows).await?;

    // 7. Simpan PO untuk **kedua** kemungkinan, dengan status yang berbeda.
    //
    //    Awalnya PO hanya dibuat bila hasil lolos auto-accept. Itu keliru secara alur
    //    kerja: hasil yang perlu ditinjau adalah **kasus normal** (paling sering justru
    //    itu), sehingga operator tidak punya apa pun untuk dibuka — halaman review
    //    kosong dan tombol "Setujui" tidak pernah bisa dipakai. Ditemukan lewat
    //    tangkapan layar /po/:id/review yang menampilkan "tidak ada nilai mesin".
    //
    //    Sekarang: `auto_accepted` bila lolos, `needs_review` bila tidak. Yang tidak
    //    berubah adalah aturan kerasnya — **tidak ada jalur ke `approved`**; status itu
    //    hanya bisa diberikan manusia lewat halaman review.
    // 5b. Tautkan ke supplier di master data.
    //
    //     Sebelumnya `analysis_to_new_po(&analysis, None, None)` dipanggil dengan
    //     `supplier_id = None` dan `po_core::supplier_match` tidak pernah dipakai di
    //     jalur mana pun (hanya ada uji unitnya sendiri). Akibatnya setiap PO hasil
    //     ekstraksi tampil dengan "Pemasok: belum dikenali" — ketahuan dari tangkapan
    //     layar BAB 4 — meski vendornya ada di master data dengan NPWP yang sama.
    //
    //     Yang **tidak** berubah: penggabungan otomatis tetap hanya untuk kecocokan kuat
    //     (NPWP sama atau nama identik, `MatchOutcome::Exact`). Kecocokan samar hanya
    //     disarankan dan disimpan sebagai catatan, tidak dipakai mengisi kolom.
    let supplier_id = cocokkan_supplier(pool, &analysis).await?;

    let mut po_id = None;
    if let Some(new_po) = analysis_to_new_po(&analysis, supplier_id, None) {
        let status_awal = analysis.status();
        let kandidat = po_db::models::NewPurchaseOrder {
            status: status_awal.to_string(),
            ..new_po
        };
        match po_db::repo::insert_po(pool, &kandidat).await {
            Ok(id) => po_id = Some(id),
            Err(po_db::DbError::Constraint(msg)) => {
                // Nomor PO sudah ada (V8). Jangan buat PO kedua: job tetap needs_review
                // tanpa PO, dan sebabnya dicatat agar terlihat di halaman daftar job.
                tracing::warn!(%msg, "PO duplikat; job ditandai needs_review tanpa PO baru");
            }
            Err(e) => return Err(PipelineError::Db(e)),
        }
    } else {
        // Data minimum tidak lengkap (mis. tanggal tidak terbaca). Job tetap selesai
        // supaya operator melihat sebabnya, bukan job yang menggantung selamanya.
        tracing::warn!(
            job_id,
            "hasil ekstraksi tidak dapat menjadi PO (data minimum tidak lengkap)"
        );
    }

    // Status job mengikuti hasil analisis, bukan keberadaan PO: job yang menghasilkan PO
    // `needs_review` tetap "needs_review", sehingga antrean tinjauan tidak berbohong.
    let status = if po_id.is_some() {
        analysis.status()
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

/// Nama supplier yang **terbaca dari dokumen**, bukan dari pencocokan master data.
///
/// Sebelumnya tidak ada tempat menyimpan nama ini: `purchase_orders` hanya punya
/// `supplier_id`, sehingga vendor yang tidak dikenali hilang sama sekali dan halaman
/// menampilkan "belum dikenali" — padahal namanya ada di dokumen. `notes` dipakai sebagai
/// tempat menyimpan karena sudah tampil di halaman detail dan sudah dipakai operator.
///
/// Bila sudah ada catatan dari dokumen, catatan itu dipertahankan dan nama vendor
/// ditambahkan di belakangnya.
fn catatan_dengan_pemasok(analysis: &Analysis) -> Option<String> {
    let nama = analysis
        .po
        .supplier
        .as_ref()
        .map(|s| s.name.trim())
        .filter(|n| !n.is_empty() && *n != "—");

    let catatan = analysis
        .po
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());

    match (catatan, nama) {
        (Some(c), Some(n)) => Some(format!("{c}\nPemasok terbaca: {n}")),
        (None, Some(n)) => Some(format!("Pemasok terbaca: {n}")),
        (Some(c), None) => Some(c.to_string()),
        (None, None) => None,
    }
}

/// Cocokkan supplier hasil ekstraksi ke master data.
///
/// Kegagalan membaca master data tidak boleh menggagalkan seluruh ekstraksi: PO masih
/// berguna walau vendornya belum dikenali, dan operator bisa memperbaikinya kemudian.
/// Karena itu galat database di sini dicatat sebagai peringatan, bukan diteruskan.
///
/// Nilainya hanya id supplier bila kecocokannya **kuat** (`MatchOutcome::Exact`: NPWP
/// sama atau nama identik). `Suggested` tidak dipakai — menautkan PO ke vendor yang salah
/// lebih merusak daripada tidak menautkan sama sekali.
async fn cocokkan_supplier(
    pool: &sqlx::SqlitePool,
    analysis: &Analysis,
) -> Result<Option<i64>, PipelineError> {
    let Some(supplier) = analysis.po.supplier.as_ref() else {
        return Ok(None);
    };

    let kandidat = match po_db::repo::supplier_candidates(pool).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, "master data supplier tidak terbaca; PO tanpa pemasok");
            return Ok(None);
        }
    };

    let hasil = po_core::supplier_match::match_supplier(
        Some(&supplier.name),
        supplier.npwp.as_deref(),
        &kandidat,
        po_core::supplier_match::MatchConfig::default(),
    );

    // `Suggested` dicatat agar terlihat di log: operator perlu tahu ada kandidat yang
    // mirip, tanpa sistem mengambil keputusan sendiri.
    if let po_core::supplier_match::MatchOutcome::Suggested { name, score, .. } = &hasil {
        tracing::info!(
            kandidat = %name,
            skor = score,
            "supplier mirip ditemukan; tidak dipakai otomatis (perlu konfirmasi operator)"
        );
    }

    Ok(hasil.supplier_id())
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
        notes: catatan_dengan_pemasok(analysis),
        priority: analysis.priority(),
        priority_source: analysis.priority.source(),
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

/// Direktori sementara unik untuk satu job.
///
/// Sebelumnya semua job memakai `po-raster-{pid}` / `po-pre-{pid}` yang sama.
/// `rasterize()` mengumpulkan *seluruh* `*.png` di direktori itu, dan jalur galat
/// (`?` pada OCR) melewati `remove_dir_all` — sehingga halaman dari job yang gagal
/// bocor ke ekstraksi berikutnya (teks dokumen lain tercampur ke PO ini). Penghitung
/// atomik + nanos membuat setiap direktori milik satu job saja, dan
/// [`TempDirGuard`] membersihkannya di semua jalur keluar.
fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("{prefix}-{}-{n}-{nanos}", std::process::id()))
}

/// Pengaman yang menghapus direktori sementara saat keluar dari scope (termasuk
/// jalur `?`/panic), sehingga job yang gagal tidak meninggalkan halaman raster
/// untuk job berikutnya.
struct TempDirGuard(std::path::PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Tolak PDF yang halamannya melebihi batas sebelum rasterisasi/OCR dimulai.
///
/// `check_page_count` sudah ada sejak E6 tetapi tidak pernah dipanggil di jalur
/// produksi: PDF 100 halaman tetap dirasterisasi penuh, di-OCR per halaman, lalu
/// dikirim sebagai satu teks raksasa ke LLM (biaya + waktu tak terbatas). Batas
/// 15 halaman (`robustness::MAX_PAGES`) kini ditegakkan di sini.
fn tolak_bila_terlalu_banyak_halaman(pages: u32) -> Result<(), PipelineError> {
    match po_core::robustness::check_page_count(Some(pages)) {
        po_core::robustness::Precheck::Accepted { .. } => Ok(()),
        po_core::robustness::Precheck::Rejected { code, message } => {
            Err(PipelineError::Rejected { code, message })
        }
    }
}

/// Ambil teks dari berkas apa pun: PDF (text layer → langsung, scan → rasterisasi + OCR)
/// atau gambar (OCR langsung).
pub async fn run_ocr(
    file: &Path,
    engine: &dyn po_ocr::OcrEngine,
) -> Result<(String, Option<f32>), PipelineError> {
    if po_ocr::is_pdf(file) {
        match po_ocr::pdf::inspect(file).await {
            Ok(po_ocr::pdf::PdfContent::TextLayer { text, pages }) => {
                tolak_bila_terlalu_banyak_halaman(pages)?;
                // PDF digital: tidak perlu OCR sama sekali. Keyakinan 1.0 karena teks
                // berasal langsung dari berkas, bukan dari pengenalan karakter.
                return Ok((text, Some(1.0)));
            }
            Ok(po_ocr::pdf::PdfContent::NeedsOcr { pages }) => {
                tolak_bila_terlalu_banyak_halaman(pages)?;
                let out_dir = unique_temp_dir("po-raster");
                let _guard = TempDirGuard(out_dir.clone());
                let pages = po_ocr::pdf::rasterize(file, &out_dir, 300)
                    .await
                    .map_err(|e| PipelineError::Ocr(e.to_string()))?;

                let mut texts = Vec::with_capacity(pages.len());
                let mut confs = Vec::with_capacity(pages.len());
                for page in &pages {
                    // Tahap [4] `docs/02`: preprocessing sebelum OCR. Satu-satunya
                    // implementasi ada di `po_ocr::preprocess`, dan `eval` (E1) memakai
                    // fungsi yang sama — supaya angka CER di BAB 5 benar-benar mengukur
                    // jalur yang dipakai aplikasi.
                    let prepared = preprocess_for_ocr(page, &out_dir);
                    let r = engine
                        .recognize(&prepared)
                        .await
                        .map_err(|e| PipelineError::Ocr(e.to_string()))?;
                    texts.push(r.text);
                    if let Some(c) = r.mean_confidence {
                        confs.push(c);
                    }
                }
                let mean = if confs.is_empty() {
                    None
                } else {
                    Some(confs.iter().sum::<f32>() / confs.len() as f32)
                };
                return Ok((texts.join("\n\n"), mean));
            }
            Err(po_ocr::pdf::PdfError::ToolMissing { .. }) => {
                // Poppler tidak ada: beri pesan yang jelas, jangan mengarang teks.
                return Err(PipelineError::Ocr(po_ocr::pdf::POPPLER_HINT.to_string()));
            }
            Err(e) => return Err(PipelineError::Ocr(e.to_string())),
        }
    }

    let out_dir = unique_temp_dir("po-pre");
    let _guard = TempDirGuard(out_dir.clone());
    let prepared = preprocess_for_ocr(file, &out_dir);
    let r = engine
        .recognize(&prepared)
        .await
        .map_err(|e| PipelineError::Ocr(e.to_string()))?;
    Ok((r.text, r.mean_confidence))
}

/// Terapkan preprocessing pada satu gambar; bila gagal, pakai berkas aslinya.
///
/// Kegagalan preprocessing **tidak** boleh menggagalkan job: OCR pada citra mentah masih
/// jauh lebih berguna daripada pesan galat. Kejadian ini dicatat sebagai peringatan agar
/// tidak hilang diam-diam, dan alasan kegagalannya (PNG 16-bit, format tak dikenal) tetap
/// bisa ditelusuri dari log.
///
/// `out_dir` adalah direktori milik job pemanggil (lihat [`unique_temp_dir`]); hasil
/// preprocessing ditulis di sana dan dibersihkan pemanggil lewat [`TempDirGuard`].
fn preprocess_for_ocr(path: &Path, out_dir: &Path) -> std::path::PathBuf {
    let out = out_dir.join(format!(
        "{}.png",
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("page")
    ));
    match po_ocr::preprocess::preprocess_png_file(path, &out) {
        Ok(skew) => {
            tracing::debug!(file = %path.display(), skew_deg = skew, "preprocessing selesai");
            out
        }
        Err(e) => {
            tracing::warn!(
                file = %path.display(),
                error = %e,
                "preprocessing dilewati; OCR memakai citra mentah"
            );
            path.to_path_buf()
        }
    }
}

/// SHA-256 heksadesimal untuk deteksi duplikat berkas.
///
/// Implementasinya ada di `po_auth::sha256_hex` (dipakai bersama dengan hashing token
/// sesi) sehingga hanya ada **satu** algoritma di seluruh workspace. Vektor uji standar
/// diperiksa di test modul ini dan di `po-auth`.
pub fn sha256_hex(data: &[u8]) -> String {
    // Satu implementasi SHA-256 untuk seluruh workspace (lihat `po_auth::sha256_hex`).
    // Duplikasi algoritma kriptografi adalah sumber bug yang tidak perlu.
    po_auth::sha256_hex(data)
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
        assert_eq!(sha256_hex(&[b'x'; 55]).len(), 64);
        assert_eq!(sha256_hex(&[b'x'; 64]).len(), 64);
        assert_ne!(sha256_hex(&[b'x'; 55]), sha256_hex(&[b'x'; 64]));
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
        assert_eq!(
            a.findings
                .iter()
                .filter(|f| f.severity.is_critical())
                .count(),
            0
        );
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
        let ctx =
            ValidationContext::new(today()).with_existing_po_number(Some("PO/2026/00123".into()));
        let a = analyze(SAMPLE, &provider, Thresholds::default(), &ctx, Some(0.95))
            .await
            .unwrap();
        assert!(a.findings.iter().any(|f| f.code == "V8"));
        assert_eq!(a.status(), "needs_review");
    }

    #[tokio::test]
    async fn field_scores_mencakup_field_kritis_dan_item() {
        let provider = MockProvider::deterministic();
        let a = analyze(
            SAMPLE,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            None,
        )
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
        let baik = analyze(
            SAMPLE,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            Some(0.99),
        )
        .await
        .unwrap();
        let buruk = analyze(
            SAMPLE,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            Some(0.3),
        )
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
        let err = analyze_output(
            &output,
            None,
            Thresholds::default(),
            &ValidationContext::new(today()),
        )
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
        let a = analyze_output(
            &output,
            None,
            Thresholds::default(),
            &ValidationContext::new(today()),
        )
        .unwrap();
        // banyak field kosong → temuan kritis → needs_review, bukan panic
        assert_eq!(a.status(), "needs_review");
        assert!(a.summary.critical > 0);
    }

    #[tokio::test]
    async fn konversi_ke_new_po() {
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
        let new_po = analysis_to_new_po(&a, Some(1), Some(2)).expect("harus bisa dikonversi");
        assert_eq!(new_po.po_number, "PO/2026/00123");
        assert_eq!(new_po.subtotal, 2_270_000);
        assert_eq!(new_po.total_amount, 2_519_700);
        assert_eq!(new_po.items.len(), 2);
        assert_eq!(new_po.items[0].line_total, 1_250_000);
        assert_eq!(new_po.items[0].unit.as_deref(), Some("meter"));
        assert_eq!(new_po.supplier_id, Some(1));
    }

    /// Teks dengan banner SEGERA — bentuk yang benar-benar muncul di dokumen dataset.
    fn sample_mendesak() -> String {
        SAMPLE.replace(
            "TOTAL Rp 2.519.700",
            "Prioritas : SEGERA (mendesak)\nTOTAL Rp 2.519.700",
        )
    }

    #[tokio::test]
    async fn prioritas_mendesak_terbaca_dari_teks_dan_tersimpan_di_new_po() {
        // Rantai yang diuji: teks OCR → analisis → `NewPurchaseOrder` → kolom database.
        // Tanpa uji ini, nilai prioritas bisa "hilang" di antara analisis dan penyimpanan
        // (dua tempat berbeda), dan yang terlihat di UI hanya `normal` selamanya.
        let provider = MockProvider::deterministic();
        let a = analyze(
            &sample_mendesak(),
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            Some(0.95),
        )
        .await
        .unwrap();

        assert_eq!(a.priority(), po_core::Priority::Urgent);
        assert!(!a.priority.is_conflict(), "LLM dan dokumen sepakat");

        let new_po = analysis_to_new_po(&a, Some(1), None).expect("bisa dikonversi");
        assert_eq!(new_po.priority, po_core::Priority::Urgent);
        assert_eq!(new_po.priority_source, po_core::PrioritySource::Dokumen);
    }

    #[tokio::test]
    async fn prioritas_normal_tidak_pernah_mengaku_dari_dokumen_bila_tidak_ada_label() {
        // SAMPLE tidak memuat baris Prioritas. Yang benar: normal, dan **bukan** dari
        // dokumen (tidak ada bukti tertulis) — supaya presisi deteksi tidak menggelembung.
        let provider = MockProvider::deterministic();
        let a = analyze(
            SAMPLE,
            &provider,
            Thresholds::default(),
            &ValidationContext::new(today()),
            None,
        )
        .await
        .unwrap();
        assert_eq!(a.priority(), po_core::Priority::Normal);
        let new_po = analysis_to_new_po(&a, None, None).expect("bisa dikonversi");
        assert_eq!(
            new_po.priority_source,
            po_core::PrioritySource::TidakDiketahui
        );
    }

    #[tokio::test]
    async fn teks_dokumen_mengalahkan_label_model_yang_bertentangan() {
        // Model berkata "normal", dokumen bertanda SEGERA. Sistem harus memilih yang
        // mendesak **dan** menandainya sebagai konflik, bukan diam-diam percaya model.
        let output = po_llm::ExtractionOutput {
            // JSON mentah biasa — bukan `format!`: tidak ada placeholder yang perlu diisi,
            // dan `format!("{{...")` hanya menambah kurung kurawal ganda yang mudah salah.
            raw: r#"{"po_number": "PO/2026/00123", "po_date": "2026-11-20",
                     "subtotal": 2270000, "tax_rate": 0.11, "tax_amount": 249700,
                     "total_amount": 2519700, "priority": "normal"}"#
                .to_string(),
            model: "m".into(),
            provider: "p".into(),
            tokens_used: None,
            latency_ms: 1,
            finish_reason: None,
        };
        let a = analyze_output_with_text(
            &output,
            &sample_mendesak(),
            Some(0.95),
            Thresholds::default(),
            &ValidationContext::new(today()),
        )
        .unwrap();

        assert!(a.priority.is_conflict());
        assert_eq!(a.priority(), po_core::Priority::Urgent);
        assert!(a.priority.note().is_some());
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
        let a = analyze_output(
            &output,
            None,
            Thresholds::default(),
            &ValidationContext::new(today()),
        )
        .unwrap();
        assert!(analysis_to_new_po(&a, None, None).is_none());
    }

    #[test]
    fn direktori_sementara_selalu_unik() {
        // Dua job tidak boleh berbagi direktori raster/preprocess: halaman job
        // pertama yang tertinggal akan tercampur ke teks job kedua.
        let a = unique_temp_dir("po-raster");
        let b = unique_temp_dir("po-raster");
        assert_ne!(a, b, "setiap job harus mendapat direktori sendiri");
        assert!(a.starts_with(std::env::temp_dir()));
    }

    #[test]
    fn batas_halaman_ditegakkan_sebelum_rasterisasi() {
        use po_core::robustness::MAX_PAGES;
        assert!(tolak_bila_terlalu_banyak_halaman(MAX_PAGES).is_ok());
        let err = tolak_bila_terlalu_banyak_halaman(MAX_PAGES + 1).unwrap_err();
        assert!(
            matches!(
                err,
                PipelineError::Rejected {
                    code: "E6-TOO-MANY-PAGES",
                    ..
                }
            ),
            "halaman berlebih harus ditolak dengan kode E6, dapat {err:?}"
        );
    }
}
