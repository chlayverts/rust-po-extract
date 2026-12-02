//! # eval — pengukuran akurasi ekstraksi PO (BAB 5)
//!
//! Menjalankan pipeline pada seluruh dataset, membandingkan hasilnya dengan ground truth,
//! lalu menulis laporan Markdown + CSV yang bisa langsung ditempel ke skripsi.
//!
//! ```bash
//! # tanpa API key (mock heuristik) — bisa dijalankan kapan saja
//! cargo run -p eval -- --dataset data/synthetic/documents --provider mock
//!
//! # dengan model cloud (butuh OPENAI_API_KEY)
//! cargo run -p eval -- --dataset data/synthetic/documents --provider openai --model gpt-4o-mini
//!
//! # mode fixture: ground truth dirusak terkendali (menguji alur evaluasi & kalibrasi)
//! cargo run -p eval -- --dataset data/synthetic/documents --provider mock --fixture
//! ```
//!
//! Keluaran: `eval/report.md`, `eval/metrics.csv`, `eval/details.csv`.

mod metrics;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::Parser;
use metrics::{compare, generalize_field_path, Outcome, Report, Value};
use po_core::confidence::Decision;
use po_core::schema::{NormalizedPo, RawExtraction};
use po_core::validate::{validate, Severity, ValidationContext};
use po_llm::{mock::MockProvider, LlmProvider, LlmOptions};

#[derive(Parser, Debug)]
#[command(
    name = "eval",
    version,
    about = "Ukur akurasi ekstraksi PO terhadap ground truth (BAB 5)"
)]
struct Cli {
    /// Folder berisi dokumen (`PO-0001/expected.json`, ...).
    #[arg(long, default_value = "data/synthetic/documents")]
    dataset: PathBuf,

    /// `mock` (heuristik, tanpa API key) | `openai` | `gemini` | `groq`.
    #[arg(long, default_value = "mock")]
    provider: String,

    /// Nama model (default per provider).
    #[arg(long)]
    model: Option<String>,

    /// Mode fixture: pakai ground truth yang dirusak terkendali (menguji jalur evaluasi).
    #[arg(long)]
    fixture: bool,

    /// Peluang field dihilangkan pada mode fixture.
    #[arg(long, default_value_t = 0.10)]
    drop_field: f64,

    /// Peluang digit nominal berubah pada mode fixture.
    #[arg(long, default_value_t = 0.10)]
    digit_flip: f64,

    /// Batasi jumlah dokumen (untuk uji cepat / menghemat biaya API).
    #[arg(long)]
    limit: Option<usize>,

    /// Hanya evaluasi kategori tertentu (`digital`, `scan`, `photo`, `broken`).
    #[arg(long)]
    category: Option<String>,

    /// Toleransi nominal dalam rupiah.
    #[arg(long, default_value_t = 1.0)]
    tolerance: f64,

    /// Tanggal acuan aturan V2 (YYYY-MM-DD). Default: 2026-12-02 (tetap, agar hasil
    /// dapat direproduksi kapan pun dijalankan).
    #[arg(long, default_value = "2026-12-02")]
    today: String,

    /// Folder keluaran laporan.
    #[arg(long, default_value = "eval")]
    out: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_target(false)
        .try_init()
        .ok();

    let cli = Cli::parse();
    let today = NaiveDate::parse_from_str(&cli.today, "%Y-%m-%d")
        .with_context(|| format!("--today '{}' bukan format YYYY-MM-DD", cli.today))?;

    let docs = collect_documents(&cli.dataset, cli.category.as_deref())?;
    if docs.is_empty() {
        anyhow::bail!(
            "tidak ada dokumen di {}. Jalankan dulu: python3 tools/dataset/build.py",
            cli.dataset.display()
        );
    }
    let docs: Vec<Doc> = match cli.limit {
        Some(n) => docs.into_iter().take(n).collect(),
        None => docs,
    };

    let provider = build_provider(&cli)?;
    println!("provider : {}", provider.name());
    println!("model    : {}", provider.model());
    println!("dokumen  : {} ({})", docs.len(), cli.dataset.display());

    let mut report = Report::default();
    let mut details: Vec<String> = Vec::new();

    details.push("dokumen,kategori,field,prediksi,ground_truth,hasil,confidence".to_string());

    for doc in &docs {
        let gt_text = std::fs::read_to_string(&doc.expected_path)
            .with_context(|| format!("gagal membaca {}", doc.expected_path.display()))?;
        let gt_raw: RawExtraction = serde_json::from_str(&gt_text)
            .with_context(|| format!("ground truth bukan JSON sah: {}", doc.expected_path.display()))?;
        let gt = gt_raw.normalize();

        // Teks masukan: utamakan hasil OCR bila ada, selain itu teks yang "terlihat
        // seperti PO" (dibangkitkan dari ground truth) untuk menguji jalur LLM saja.
        let input_text = match std::fs::read_to_string(doc.source_text_path()) {
            Ok(t) => t,
            Err(_) => synthesize_ocr_text(&gt),
        };

        let output = if cli.fixture {
            // Mode fixture: provider mock membaca ground truth lalu merusaknya.
            let p = MockProvider::with_fixture_dir(
                &doc.dir,
                po_llm::mock::Perturbation {
                    drop_field: cli.drop_field,
                    digit_flip: cli.digit_flip,
                    drop_unit: 0.2,
                },
            );
            p.extract(&input_text).await
        } else {
            provider.extract(&input_text).await
        };

        let predicted = match output {
            Ok(o) => match po_core::schema::parse_llm_json(&o.raw) {
                Ok(raw) => raw.normalize(),
                Err(e) => {
                    details.push(format!(
                        "{},{},<parse>,gagal,OK,parse_error,",
                        doc.id, doc.category
                    ));
                    eprintln!("{}: JSON tidak valid ({e})", doc.id);
                    RawExtraction::default().normalize()
                }
            },
            Err(e) => {
                eprintln!("{}: provider gagal ({e})", doc.id);
                RawExtraction::default().normalize()
            }
        };

        // Skor sistem (untuk analisis kalibrasi)
        let findings = validate(&predicted, &ValidationContext::new(today));
        let critical = findings.iter().any(|f| f.severity == Severity::Critical);
        let decision = if critical {
            Decision::Reject
        } else if predicted.total_amount.is_some() {
            Decision::AutoAccept
        } else {
            Decision::Review
        };
        *report
            .decisions
            .entry(decision.label().to_string())
            .or_insert(0) += 1;

        let fields = compare_documents(&predicted, &gt, cli.tolerance);
        let mut doc_all_correct = true;
        let mut doc_critical_wrong = false;

        for (field, pred, truth, outcome) in fields {
            let generalized = generalize_field_path(&field);
            let stats = report.entry(&generalized);
            stats.add(outcome, None);

            if outcome != Outcome::TruePositive && outcome != Outcome::TrueNegative {
                doc_all_correct = false;
                if po_core::confidence::is_critical_field(&field) {
                    doc_critical_wrong = true;
                }
                details.push(format!(
                    "{},{},{},{},{},{:?},",
                    doc.id,
                    doc.category,
                    field,
                    pred.describe(),
                    truth.describe(),
                    outcome
                ));
            }
        }

        report.documents += 1;
        if doc_all_correct {
            report.documents_exact += 1;
        }
        if decision == Decision::AutoAccept {
            report.auto_accept_total += 1;
            if doc_critical_wrong {
                report.auto_accept_but_wrong += 1;
            }
        }

        println!(
            "  {} [{:<7}] {} field, {}",
            doc.id,
            doc.category,
            report.fields.len(),
            if doc_all_correct { "tepat" } else { "ada selisih" }
        );
    }

    // ---- keluaran ----
    std::fs::create_dir_all(&cli.out)?;
    let md = render_markdown(&cli, &report, docs.len());
    let report_path = cli.out.join("report.md");
    std::fs::write(&report_path, md)?;

    let csv = render_csv(&report);
    std::fs::write(cli.out.join("metrics.csv"), csv)?;

    std::fs::write(cli.out.join("details.csv"), details.join("\n") + "\n")?;

    println!();
    println!("mikro F1         : {:.3}", report.micro_f1());
    println!("makro F1         : {:.3}", report.macro_f1());
    println!("dokumen tepat    : {:.1}%", report.document_success_rate() * 100.0);
    println!("presisi auto-acc : {:.1}%", report.auto_accept_precision() * 100.0);
    println!();
    println!("laporan: {}", report_path.display());
    println!("metrik : {}", cli.out.join("metrics.csv").display());
    println!("detail : {}", cli.out.join("details.csv").display());

    Ok(())
}

// ---------------------------------------------------------------------------
// Dataset
// ---------------------------------------------------------------------------

struct Doc {
    id: String,
    category: String,
    dir: PathBuf,
    expected_path: PathBuf,
}

impl Doc {
    /// Berkas teks OCR pendamping (`source.txt`), bila dataset menyediakannya.
    fn source_text_path(&self) -> PathBuf {
        self.dir.join("source.txt")
    }
}

fn collect_documents(root: &Path, category: Option<&str>) -> Result<Vec<Doc>> {
    let mut out = Vec::new();
    let entries = std::fs::read_dir(root)
        .with_context(|| format!("tidak bisa membaca folder {}", root.display()))?;

    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    for dir in dirs {
        let expected_path = dir.join("expected.json");
        if !expected_path.exists() {
            continue;
        }
        let id = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string();

        // Kategori diambil dari notes.md ("**Kategori**: digital").
        let category = read_category(&dir).unwrap_or_else(|| "unknown".to_string());
        out.push(Doc {
            id,
            category,
            dir,
            expected_path,
        });
    }

    if let Some(want) = category {
        out.retain(|d| d.category == want);
    }
    Ok(out)
}

fn read_category(dir: &Path) -> Option<String> {
    let notes = std::fs::read_to_string(dir.join("notes.md")).ok()?;
    for line in notes.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("- **Kategori**:") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// Buat "teks OCR" dari ground truth, untuk dokumen yang tidak punya `source.txt`.
///
/// Tujuannya bukan meniru Tesseract, melainkan memberi masukan yang formatnya menyerupai
/// teks PO sehingga baseline heuristik punya peluang adil. Keluaran Tesseract yang asli
/// bisa direkam ke `source.txt` saat menjalankan OCR sungguhan (`po-app extract --dump-text`).
fn synthesize_ocr_text(po: &NormalizedPo) -> String {
    let mut s = String::from("PURCHASE ORDER\n");
    if let Some(n) = &po.po_number {
        s.push_str(&format!("No. PO : {n}\n"));
    }
    if let Some(d) = po.po_date {
        s.push_str(&format!("Tanggal : {}\n", po_core::date::format_date_id(d)));
    }
    if let Some(sup) = &po.supplier {
        s.push_str(&format!("Kepada : {}\n", sup.name));
        if let Some(n) = &sup.npwp {
            s.push_str(&format!("NPWP: {n}\n"));
        }
    }
    s.push_str("No Deskripsi Qty Satuan Harga Satuan Jumlah\n");
    for i in &po.items {
        s.push_str(&format!(
            "{} {} {} {} {} {}\n",
            i.line_no,
            i.description,
            i.qty.unwrap_or(0.0) as i64,
            i.unit.clone().unwrap_or_default(),
            po_core::money::format_thousands(i.unit_price.unwrap_or_default().as_i64()),
            po_core::money::format_thousands(i.line_total.unwrap_or_default().as_i64()),
        ));
    }
    s.push_str(&format!(
        "Subtotal {}\n",
        po_core::money::format_thousands(po.subtotal_or_zero().as_i64())
    ));
    s.push_str(&format!(
        "PPN 11% {}\n",
        po_core::money::format_thousands(po.tax_or_zero().as_i64())
    ));
    s.push_str(&format!(
        "TOTAL Rp {}\n",
        po_core::money::format_thousands(po.total_or_zero().as_i64())
    ));
    s
}

// ---------------------------------------------------------------------------
// Perbandingan
// ---------------------------------------------------------------------------

/// Bandingkan seluruh field yang dievaluasi.
fn compare_documents(
    pred: &NormalizedPo,
    truth: &NormalizedPo,
    tolerance: f64,
) -> Vec<(String, Value, Value, Outcome)> {
    let mut out = Vec::new();

    let mut push = |field: &str, p: Value, t: Value| {
        let o = compare(&p, &t, Some(tolerance));
        out.push((field.to_string(), p, t, o));
    };

    push(
        "po_number",
        Value::text(pred.po_number.as_deref()),
        Value::text(truth.po_number.as_deref()),
    );
    push(
        "po_date",
        Value::text(pred.po_date.map(|d| d.to_string()).as_deref()),
        Value::text(truth.po_date.map(|d| d.to_string()).as_deref()),
    );
    push(
        "supplier.name",
        Value::text(pred.supplier.as_ref().map(|s| s.name.as_str())),
        Value::text(truth.supplier.as_ref().map(|s| s.name.as_str())),
    );
    push(
        "supplier.npwp",
        Value::text(
            pred.supplier
                .as_ref()
                .and_then(|s| s.npwp.as_deref()),
        ),
        Value::text(
            truth
                .supplier
                .as_ref()
                .and_then(|s| s.npwp.as_deref()),
        ),
    );
    push(
        "subtotal",
        Value::number(pred.subtotal.map(|v| v.as_i64())),
        Value::number(truth.subtotal.map(|v| v.as_i64())),
    );
    push(
        "tax_amount",
        Value::number(pred.tax_amount.map(|v| v.as_i64())),
        Value::number(truth.tax_amount.map(|v| v.as_i64())),
    );
    push(
        "shipping",
        Value::number(pred.shipping.map(|v| v.as_i64())),
        Value::number(truth.shipping.map(|v| v.as_i64())),
    );
    push(
        "discount",
        Value::number(pred.discount.map(|v| v.as_i64())),
        Value::number(truth.discount.map(|v| v.as_i64())),
    );
    push(
        "total_amount",
        Value::number(pred.total_amount.map(|v| v.as_i64())),
        Value::number(truth.total_amount.map(|v| v.as_i64())),
    );
    push(
        "items.count",
        Value::number(Some(pred.items.len() as i64)),
        Value::number(Some(truth.items.len() as i64)),
    );

    // Item: cocokkan berdasarkan line_no agar urutan yang berbeda tidak dianggap salah.
    let n = std::cmp::max(pred.items.len(), truth.items.len()) as u32;
    for line_no in 1..=n {
        let p = pred.items.iter().find(|i| i.line_no == line_no);
        let t = truth.items.iter().find(|i| i.line_no == line_no);

        let p_desc = Value::text(p.map(|i| i.description.as_str()));
        let t_desc = Value::text(t.map(|i| i.description.as_str()));
        if t_desc.is_missing() && p_desc.is_missing() {
            continue; // tidak ada di kedua sisi
        }
        push(&format!("items[{line_no}].description"), p_desc, t_desc);

        push(
            &format!("items[{line_no}].qty"),
            Value::real(p.and_then(|i| i.qty)),
            Value::real(t.and_then(|i| i.qty)),
        );
        push(
            &format!("items[{line_no}].unit"),
            Value::text(p.and_then(|i| i.unit.as_deref())),
            Value::text(t.and_then(|i| i.unit.as_deref())),
        );
        push(
            &format!("items[{line_no}].unit_price"),
            Value::number(p.and_then(|i| i.unit_price).map(|v| v.as_i64())),
            Value::number(t.and_then(|i| i.unit_price).map(|v| v.as_i64())),
        );
        push(
            &format!("items[{line_no}].line_total"),
            Value::number(p.and_then(|i| i.line_total).map(|v| v.as_i64())),
            Value::number(t.and_then(|i| i.line_total).map(|v| v.as_i64())),
        );
    }

    out
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

fn build_provider(cli: &Cli) -> Result<Box<dyn LlmProvider>> {
    if cli.fixture {
        // Provider dibuat per dokumen di dalam loop; di sini hanya penanda.
        return Ok(Box::new(MockProvider::deterministic()));
    }
    po_llm::provider_from_config(&cli.provider, cli.model.as_deref(), LlmOptions::default())
        .map_err(|e| anyhow::anyhow!("{e}"))
}

// ---------------------------------------------------------------------------
// Keluaran laporan
// ---------------------------------------------------------------------------

fn render_markdown(cli: &Cli, report: &Report, _n: usize) -> String {
    let mut s = String::new();
    s.push_str("# Laporan Evaluasi Ekstraksi PO\n\n");
    s.push_str(&format!("- Provider: `{}`\n", cli.provider));
    if cli.fixture {
        s.push_str(&format!(
            "- Mode: **fixture** (ground truth dirusak: drop {:.0}%, digit flip {:.0}%)\n",
            cli.drop_field * 100.0,
            cli.digit_flip * 100.0
        ));
    }
    s.push_str(&format!("- Dataset: `{}`\n", cli.dataset.display()));
    s.push_str(&format!("- Dokumen: {}\n", report.documents));
    s.push_str(&format!("- Toleransi nominal: Rp {:.0}\n", cli.tolerance));
    s.push_str(&format!("- Tanggal acuan V2: {}\n\n", cli.today));

    s.push_str("## Ringkasan\n\n");
    s.push_str("| Metrik | Nilai |\n|---|---|\n");
    s.push_str(&format!("| Mikro F1 | {:.3} |\n", report.micro_f1()));
    s.push_str(&format!("| Makro F1 | {:.3} |\n", report.macro_f1()));
    s.push_str(&format!(
        "| Dokumen tepat 100% | {:.1}% ({}/{}) |\n",
        report.document_success_rate() * 100.0,
        report.documents_exact,
        report.documents
    ));
    s.push_str(&format!(
        "| Presisi auto-accept | {:.1}% ({}/{} dokumen) |\n\n",
        report.auto_accept_precision() * 100.0,
        report.auto_accept_total - report.auto_accept_but_wrong,
        report.auto_accept_total
    ));

    s.push_str("## Metrik per Field\n\n");
    s.push_str("| Field | N | TP | FP | FN | TN | Precision | Recall | F1 |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|\n");
    for f in report.sorted_fields() {
        s.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} | {:.3} | {:.3} | {:.3} |\n",
            f.field,
            f.support(),
            f.tp,
            f.fp,
            f.fn_,
            f.tn,
            f.precision(),
            f.recall(),
            f.f1()
        ));
    }

    s.push_str("\n## Distribusi Keputusan Sistem\n\n");
    s.push_str("| Keputusan | Jumlah |\n|---|---|\n");
    for (k, v) in &report.decisions {
        s.push_str(&format!("| {k} | {v} |\n"));
    }

    s.push_str("\n## Catatan Metodologi\n\n");
    s.push_str(
        "- Nilai dibandingkan **setelah normalisasi** (rupiah integer, tanggal ISO, satuan kanonik).\n\
         - `items[].*` adalah hasil generalisasi jalur field: `items[3].unit_price` → `items[].unit_price`\n\
         \x20 agar tabel terbaca dan tidak bergantung pada nomor baris.\n\
         - TN (kedua sisi kosong) dilaporkan terpisah; metrik tidak bisa dinaikkan dengan\n\
         \x20 menjawab `null` untuk semuanya karena recall akan jatuh.\n\
         - **Presisi auto-accept** adalah metrik paling praktis: dari field yang sistem terima\n\
         \x20 tanpa review, berapa yang benar. Ini inti eksperimen E6 (kalibrasi bobot confidence).\n\
         - Mode `mock` adalah **baseline heuristik**, bukan model bahasa. Selisihnya terhadap\n\
         \x20 provider sungguhan menunjukkan kontribusi LLM — argumen yang kuat di BAB 5.\n",
    );

    s
}

fn render_csv(report: &Report) -> String {
    let mut s = String::from("field,n,tp,fp,fn,tn,precision,recall,f1,mean_confidence\n");
    for f in report.sorted_fields() {
        s.push_str(&format!(
            "{},{},{},{},{},{},{:.4},{:.4},{:.4},{}\n",
            f.field,
            f.support(),
            f.tp,
            f.fp,
            f.fn_,
            f.tn,
            f.precision(),
            f.recall(),
            f.f1(),
            f.mean_confidence()
                .map(|c| format!("{c:.4}"))
                .unwrap_or_default()
        ));
    }
    s
}

/// Daftar kategori yang tersedia — dipakai pesan bantuan bila `--category` salah.
#[allow(dead_code)]
fn available_categories(root: &Path) -> BTreeSet<String> {
    collect_documents(root, None)
        .map(|d| d.into_iter().map(|x| x.category).collect())
        .unwrap_or_default()
}

impl Value {
    /// Representasi ringkas untuk CSV (tanpa koma agar tidak merusak kolom).
    fn describe(&self) -> String {
        match self {
            Value::Missing => "null".to_string(),
            Value::Text(s) => format!("\"{}\"", s.replace('"', "'")),
            Value::Number(n) => n.to_string(),
            Value::Real(v) => format!("{v:.2}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn po_minimal() -> NormalizedPo {
        NormalizedPo {
            po_number: Some("PO/2026/00001".into()),
            po_date: NaiveDate::from_ymd_opt(2026, 11, 20),
            subtotal: Some(po_core::Rupiah(1_000_000)),
            tax_amount: Some(po_core::Rupiah(110_000)),
            total_amount: Some(po_core::Rupiah(1_110_000)),
            ..Default::default()
        }
    }

    #[test]
    fn teks_sintetis_memuat_elemen_penting() {
        let t = synthesize_ocr_text(&po_minimal());
        assert!(t.contains("PURCHASE ORDER"));
        assert!(t.contains("PO/2026/00001"));
        assert!(t.contains("20 November 2026"));
        assert!(t.contains("TOTAL"));
        assert!(t.contains("1.110.000"));
    }

    #[test]
    fn perbandingan_dokumen_identik_semua_tepat() {
        let po = po_minimal();
        let res = compare_documents(&po, &po, 1.0);
        assert!(!res.is_empty());
        for (field, _, _, outcome) in &res {
            assert!(
                matches!(outcome, Outcome::TruePositive | Outcome::TrueNegative),
                "field {field} tidak tepat: {outcome:?}"
            );
        }
    }

    #[test]
    fn perbandingan_menangkap_selisih_nominal() {
        let mut pred = po_minimal();
        pred.total_amount = Some(po_core::Rupiah(1_000_000));
        let res = compare_documents(&pred, &po_minimal(), 1.0);
        let total = res
            .iter()
            .find(|(f, _, _, _)| f == "total_amount")
            .expect("harus ada field total_amount");
        assert_eq!(total.3, Outcome::FalsePositive);
    }

    #[test]
    fn toleransi_nominal_dihormati() {
        let mut pred = po_minimal();
        pred.total_amount = Some(po_core::Rupiah(1_110_001));
        let res = compare_documents(&pred, &po_minimal(), 1.0);
        let total = res.iter().find(|(f, _, _, _)| f == "total_amount").unwrap();
        assert_eq!(total.3, Outcome::TruePositive);

        let res_ketat = compare_documents(&pred, &po_minimal(), 0.0);
        let total_ketat = res_ketat
            .iter()
            .find(|(f, _, _, _)| f == "total_amount")
            .unwrap();
        assert_eq!(total_ketat.3, Outcome::FalsePositive);
    }

    #[test]
    fn describe_aman_untuk_csv() {
        assert_eq!(Value::Missing.describe(), "null");
        assert_eq!(Value::Number(42).describe(), "42");
        assert!(!Value::Text("a,b".into()).describe().contains(",b,"));
    }
}
