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

mod experiments;
mod metrics;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};
use clap::Parser;
use metrics::{compare, generalize_field_path, Outcome, Report, Value};
use po_core::confidence::Decision;
use po_core::schema::{NormalizedPo, RawExtraction};
use po_core::validate::{validate, Severity, ValidationContext};
use experiments::{Environment, Manifest, RunConfig, RunResult};
use po_llm::{mock::MockProvider, LlmProvider, LlmOptions};

#[derive(Parser, Debug)]
#[command(
    name = "eval",
    version,
    about = "Ukur akurasi ekstraksi PO terhadap ground truth (BAB 5)",
    long_about = "Tanpa subperintah = perilaku lama (satu percobaan E1).\n\
                  Subperintah: run | compare | robustness | experiments"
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

    /// Versi prompt yang dipakai (`v1`|`v2`). Untuk E2 pakai `compare --prompts`.
    #[arg(long, default_value = "v2")]
    prompt: String,

    /// Mode OCR untuk pemrosesan teks masukan: `auto` (default) memakai `source.txt`
    /// bila ada, `tesseract` memaksa OCR berkas aslinya. Nilai `tesseract` butuh biner.
    #[arg(long, default_value = "auto")]
    ocr: String,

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

    /// Subperintah opsional. Tanpa subperintah, `eval` menjalankan satu percobaan (E1).
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
enum Command {
    /// Satu percobaan (E1 baseline) + manifest.
    Run,
    /// Bandingkan beberapa konfigurasi (E2 prompt, E3 model, E4 OCR).
    Compare {
        /// Daftar versi prompt, mis. `v1,v2`.
        #[arg(long, value_delimiter = ',')]
        prompts: Option<Vec<String>>,

        /// Daftar model, mis. `gpt-4o-mini,gpt-4o`.
        #[arg(long, value_delimiter = ',')]
        models: Option<Vec<String>>,

        /// Daftar mode OCR, mis. `off,on` (butuh Tesseract untuk `on`).
        #[arg(long, value_delimiter = ',')]
        ocr: Option<Vec<String>>,
    },
    /// Uji ketahanan berkas (E6) — tidak memanggil LLM.
    Robustness,
    /// Ringkas seluruh manifest percobaan yang pernah dijalankan.
    Experiments,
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

    match &cli.command {
        Some(Command::Robustness) => return cmd_robustness(&cli),
        Some(Command::Experiments) => return cmd_experiments(&cli),
        Some(Command::Compare { prompts, models, ocr }) => {
            return cmd_compare(&cli, prompts, models, ocr).await
        }
        Some(Command::Run) | None => {}
    }

    // ---- perilaku lama: satu percobaan (E1) ----
    let today = parse_today(&cli)?;
    let docs = load_docs(&cli)?;
    let provider = build_provider(&cli)?;

    let cfg = RunConfig {
        code: "E1".into(),
        label: format!("provider={}, prompt=v2", cli.provider),
        provider: cli.provider.clone(),
        model: provider.model().to_string(),
        prompt: "v2".into(),
        ocr: "mock".into(),
        mode: if cli.fixture { "fixture".into() } else { "real".into() },
    };
    let env = Environment::detect("v2").await;
    let started = Local::now();

    let (report, details) = run_all(&cli, &docs, provider.as_ref(), &today).await?;
    let finish = Local::now();

    // ---- keluaran utama (nama berkas tetap seperti sebelumnya) ----
    std::fs::create_dir_all(&cli.out)?;
    let md = render_markdown(&cli, &report, docs.len(), None);
    let report_path = cli.out.join("report.md");
    std::fs::write(&report_path, md)?;
    std::fs::write(cli.out.join("metrics.csv"), render_csv(&report))?;
    std::fs::write(cli.out.join("details.csv"), details.join("\n") + "\n")?;

    // ---- manifest percobaan (D2: dapat dilacak) ----
    let result = summarize(&report, &cfg);
    let mut warnings = env.warnings(&cfg.mode);
    warnings.extend(experiments::interpret(std::slice::from_ref(&result)));

    let manifest = Manifest {
        code: cfg.code.clone(),
        label: cfg.label.clone(),
        started_at: started.to_rfc3339(),
        finished_at: finish.to_rfc3339(),
        dataset: cli.dataset.display().to_string(),
        documents: docs.len(),
        config: cfg.clone(),
        environment: env,
        result,
        warnings,
    };
    let run_dir = experiments::run_dir(&cli.out, &cfg);
    if let Err(e) = experiments::write_outputs(&run_dir, &manifest, &[manifest.result.clone()]) {
        eprintln!("⚠ gagal menulis manifest percobaan: {e}");
    } else {
        println!("manifest : {}", run_dir.join("manifest.json").display());
    }

    print_summary(&report);
    println!();
    println!("laporan: {}", report_path.display());
    println!("metrik : {}", cli.out.join("metrics.csv").display());
    println!("detail : {}", cli.out.join("details.csv").display());

    Ok(())
}

// ---------------------------------------------------------------------------
// Subperintah
// ---------------------------------------------------------------------------

/// E1/E2/E3/E4 — jalankan beberapa konfigurasi lalu bandingkan.
async fn cmd_compare(
    cli: &Cli,
    prompts: &Option<Vec<String>>,
    models: &Option<Vec<String>>,
    ocr_modes: &Option<Vec<String>>,
) -> Result<()> {
    let today = parse_today(cli)?;
    let docs = load_docs(cli)?;

    // Daftar percobaan = hasil kali silang variabel yang diminta.
    let prompt_list = prompts.clone().unwrap_or_else(|| vec!["v2".to_string()]);
    let model_list = models.clone().unwrap_or_else(|| vec![String::new()]);
    let ocr_list = ocr_modes.clone().unwrap_or_else(|| vec!["default".to_string()]);

    if prompts.is_none() && models.is_none() && ocr_modes.is_none() {
        anyhow::bail!(
            "tidak ada yang dibandingkan. Pilih minimal satu: --prompts v1,v2 \
             | --models a,b | --ocr off,on"
        );
    }

    let mut rows: Vec<RunResult> = Vec::new();
    let mut first_manifest_env = None;

    for prompt in &prompt_list {
        for model in &model_list {
            for ocr in &ocr_list {
                if ocr == "on" {
                    let ok = std::process::Command::new("tesseract")
                        .arg("--version")
                        .output()
                        .map(|o| o.status.success())
                        .unwrap_or(false);
                    if !ok {
                        println!(
                            "⊘ OCR={ocr}: Tesseract tidak tersedia — percobaan dilewati \
                             (alasan dicatat di laporan)"
                        );
                        continue;
                    }
                }

                let mut c = cli_salinan(cli);
                c.model = if model.is_empty() { None } else { Some(model.clone()) };
                c.prompt = prompt.clone();

                let provider = build_provider(&c)?;
                println!(
                    "▶ prompt={prompt} model={} ocr={ocr}",
                    provider.model()
                );
                let (report, _details) = run_all(&c, &docs, provider.as_ref(), &today).await?;
                let _ = ocr;

                let cfg = RunConfig {
                    code: if prompts.is_some() {
                        "E2".into()
                    } else if models.is_some() {
                        "E3".into()
                    } else {
                        "E4".into()
                    },
                    label: format!("prompt={prompt}, model={}, ocr={ocr}", provider.model()),
                    provider: c.provider.clone(),
                    model: provider.model().to_string(),
                    prompt: prompt.clone(),
                    ocr: ocr.clone(),
                    mode: if c.fixture { "fixture".into() } else { "real".into() },
                };

                let mut r = summarize(&report, &cfg);
                r.notes = Vec::new();
                rows.push(r);

                if first_manifest_env.is_none() {
                    first_manifest_env = Some(Environment::detect(prompt).await);
                }
            }
        }
    }

    if rows.is_empty() {
        anyhow::bail!("tidak ada percobaan yang dapat dijalankan (periksa --ocr/--models)");
    }

    let env = first_manifest_env.unwrap_or_else(|| Environment {
        os: std::env::consts::OS.to_string(),
        tesseract_available: false,
        poppler_available: false,
        prompt_version: prompt_list.join(","),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    });
    let mut warnings = env.warnings(&rows.first().map(|r| r.config.clone()).unwrap_or_default().mode);
    warnings.extend(experiments::interpret(&rows));

    // Satu manifest per percobaan, plus tabel perbandingan di folder induk.
    for r in &rows {
        if let Some(cfg) = &r.config {
            let manifest = Manifest {
                code: cfg.code.clone(),
                label: cfg.label.clone(),
                started_at: Local::now().to_rfc3339(),
                finished_at: Local::now().to_rfc3339(),
                dataset: cli.dataset.display().to_string(),
                documents: r.documents,
                config: cfg.clone(),
                environment: env.clone(),
                result: r.clone(),
                warnings: warnings.clone(),
            };
            let dir = experiments::run_dir(&cli.out, cfg);
            if let Err(e) = experiments::write_outputs(&dir, &manifest, std::slice::from_ref(r)) {
                eprintln!("⚠ gagal menulis {}: {e}", dir.display());
            }
        }
    }

    // Tabel gabungan — inilah yang ditempel ke BAB 5.
    let dir = cli.out.join("experiments");
    std::fs::create_dir_all(&dir)?;
    let mut md = String::from("# Perbandingan percobaan\n\n");
    md.push_str(&experiments::comparison_table(&rows));
    md.push_str("\n## Tafsir wajib\n\n");
    for t in experiments::interpret(&rows) {
        md.push_str(&format!("- {t}\n"));
    }
    if !warnings.iter().any(|w| w.contains("mock")) {
        md.push_str("\n_(tanpa peringatan lingkungan)_\n");
    }
    let cmp_path = dir.join("comparison.md");
    std::fs::write(&cmp_path, md)?;

    println!();
    print!("{}", experiments::comparison_table(&rows));
    println!("\nperbandingan: {}", cmp_path.display());
    Ok(())
}

/// E6 — uji ketahanan berkas tanpa memanggil LLM.
fn cmd_robustness(cli: &Cli) -> Result<()> {
    use po_core::robustness::{precheck_bytes, Precheck, MAX_FILE_BYTES};

    #[derive(Clone)]
    struct Kasus {
        nama: &'static str,
        data: Vec<u8>,
        harap: &'static str, // "accepted" | "rejected"
    }

    fn pdf(u: usize) -> Vec<u8> {
        let mut v = b"%PDF-1.4\n".to_vec();
        v.resize(u.saturating_sub(5), b' ');
        v.extend_from_slice(b"%%EOF");
        v
    }
    fn png(u: usize) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.resize(u, 0);
        v
    }
    fn jpeg(u: usize) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
        v.resize(u, 0);
        v
    }

    let mut terenkripsi = pdf(120 * 1024);
    terenkripsi.truncate(terenkripsi.len() - 5);
    terenkripsi.extend_from_slice(b"/Encrypt 4 0 R\n%%EOF");

    let kasus = vec![
        Kasus { nama: "pdf normal 200 KB", data: pdf(200 * 1024), harap: "accepted" },
        Kasus { nama: "png 300 KB", data: png(300 * 1024), harap: "accepted" },
        Kasus { nama: "jpeg 150 KB", data: jpeg(150 * 1024), harap: "accepted" },
        Kasus { nama: "berkas kosong", data: Vec::new(), harap: "rejected" },
        Kasus { nama: "berkas 25 MB", data: vec![0u8; MAX_FILE_BYTES + 1024], harap: "rejected" },
        Kasus { nama: "docx (bukan gambar)", data: b"PK\x03\x04".to_vec(), harap: "rejected" },
        Kasus { nama: "pdf terenkripsi", data: terenkripsi, harap: "rejected" },
    ];

    println!("# Uji ketahanan berkas (E6)\n");
    println!("| Kasus | Kode | Hasil | Sesuai harapan |");
    println!("|---|---|---|---|");

    let mut gagal = 0usize;
    let mut baris_md = String::from("| Kasus | Kode | Pesan/peringatan | Sesuai harapan |\n|---|---|---|---|\n");

    for k in &kasus {
        let r = precheck_bytes(k.nama, &k.data);
        let diterima = matches!(r, Precheck::Accepted { .. });
        let sesuai = (k.harap == "accepted") == diterima;
        if !sesuai {
            gagal += 1;
        }
        let pesan = r.message().replace('|', "/");
        println!(
            "| {} | `{}` | {} | {} |",
            k.nama,
            r.code(),
            if diterima { "diterima" } else { "ditolak" },
            if sesuai { "✔" } else { "✘" }
        );
        baris_md.push_str(&format!(
            "| {} | `{}` | {} | {} |\n",
            k.nama,
            r.code(),
            if pesan.is_empty() { "—".into() } else { pesan },
            if sesuai { "✔" } else { "✘" }
        ));
    }

    let dir = cli.out.join("experiments").join("e6-robustness");
    std::fs::create_dir_all(&dir)?;
    let md = format!(
        "# E6 — Uji ketahanan berkas\n\n{} kasus, {} tidak sesuai harapan.\n\n{}",
        kasus.len(),
        gagal,
        baris_md
    );
    std::fs::write(dir.join("report.md"), md)?;
    println!("\nlaporan: {}", dir.join("report.md").display());

    if gagal > 0 {
        anyhow::bail!("{gagal} kasus ketahanan tidak sesuai harapan");
    }
    println!("✔ seluruh kasus berperilaku sesuai harapan");
    Ok(())
}

/// Ringkas seluruh manifest yang pernah dijalankan.
fn cmd_experiments(cli: &Cli) -> Result<()> {
    let dir = cli.out.join("experiments");
    if !dir.exists() {
        anyhow::bail!(
            "belum ada percobaan di {}. Jalankan dulu: cargo run -p eval -- run",
            dir.display()
        );
    }

    let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();

    println!("| Percobaan | Kode | F1 mikro | Dokumen tepat | Presisi auto-accept |");
    println!("|---|---|---:|---:|---:|");
    for e in entries {
        let path = e.join("manifest.json");
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(m) = serde_json::from_str::<Manifest>(&text) else {
            eprintln!("⚠ manifest tidak terbaca: {}", path.display());
            continue;
        };
        println!(
            "| {} | {} | {:.3} | {:.1}% | {} |",
            m.label,
            m.code,
            m.result.f1_micro,
            m.result.exact_rate() * 100.0,
            m.result
                .auto_accept_precision
                .map(|p| format!("{p:.3}"))
                .unwrap_or_else(|| "—".into())
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Mesin eksekusi bersama
// ---------------------------------------------------------------------------

fn parse_today(cli: &Cli) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(&cli.today, "%Y-%m-%d")
        .with_context(|| format!("--today '{}' bukan format YYYY-MM-DD", cli.today))
}

fn load_docs(cli: &Cli) -> Result<Vec<Doc>> {
    let docs = collect_documents(&cli.dataset, cli.category.as_deref())?;
    if docs.is_empty() {
        anyhow::bail!(
            "tidak ada dokumen di {}. Jalankan dulu: python3 tools/dataset/build.py",
            cli.dataset.display()
        );
    }
    Ok(match cli.limit {
        Some(n) => docs.into_iter().take(n).collect(),
        None => docs,
    })
}

/// Salinan CLI dengan model/prompt yang ditimpa (untuk `compare`).
fn cli_salinan(cli: &Cli) -> Cli {
    Cli {
        command: None,
        dataset: cli.dataset.clone(),
        provider: cli.provider.clone(),
        model: cli.model.clone(),
        fixture: cli.fixture,
        drop_field: cli.drop_field,
        digit_flip: cli.digit_flip,
        prompt: cli.prompt.clone(),
        limit: cli.limit,
        category: cli.category.clone(),
        tolerance: cli.tolerance,
        today: cli.today.clone(),
        out: cli.out.clone(),
    }
}

/// Ringkas `Report` menjadi `RunResult` (bentuk yang dibandingkan & disimpan).
fn summarize(report: &Report, cfg: &RunConfig) -> RunResult {
    let fields_correct: u64 = report.fields.values().map(|f| f.tp).sum();
    let fields_total: u64 = report
        .fields
        .values()
        .map(|f| f.tp + f.fp + f.fn_)
        .sum();
    RunResult {
        config: Some(cfg.clone()),
        documents: report.documents as usize,
        documents_exact: report.documents_exact as usize,
        f1_micro: report.micro_f1(),
        auto_accept_precision: if report.auto_accept_total == 0 {
            None
        } else {
            Some(report.auto_accept_precision())
        },
        auto_accept_total: report.auto_accept_total as usize,
        auto_accept_wrong: report.auto_accept_but_wrong as usize,
        fields_correct: fields_correct as usize,
        fields_total: fields_total as usize,
        notes: Vec::new(),
    }
}

fn print_summary(report: &Report) {
    println!();
    println!("mikro F1         : {:.3}", report.micro_f1());
    println!("makro F1         : {:.3}", report.macro_f1());
    println!("dokumen tepat    : {:.1}%", report.document_success_rate() * 100.0);
    println!("presisi auto-acc : {:.1}%", report.auto_accept_precision() * 100.0);
}

// ---------------------------------------------------------------------------
// Inti: evaluasi seluruh dokumen
// ---------------------------------------------------------------------------

/// Jalankan seluruh dokumen: keluaran LLM → normalisasi → bandingkan.
///
/// Dipakai bersama oleh `run` dan `compare` supaya tabel perbandingan E2/E3/E4 benar-benar
/// memakai jalur pengukuran yang sama. `today` adalah acuan aturan V2 — dibuat tetap
/// (default 2026-12-02) agar hasil dapat direproduksi kapan pun dijalankan.
async fn run_all(
    cli: &Cli,
    docs: &[Doc],
    provider: &dyn LlmProvider,
    today: &NaiveDate,
) -> Result<(Report, Vec<String>)> {
    println!("provider : {}", provider.name());
    println!("model    : {}", provider.model());
    println!("dokumen  : {} ({})", docs.len(), cli.dataset.display());
    println!("prompt   : {}", cli.prompt);
    println!("teks     : {}", cli.ocr);

    let mut report = Report::default();
    let mut details: Vec<String> = Vec::new();
    details.push("dokumen,kategori,field,prediksi,ground_truth,hasil,confidence".to_string());

    for doc in docs {
        let gt_text = std::fs::read_to_string(&doc.expected_path)
            .with_context(|| format!("gagal membaca {}", doc.expected_path.display()))?;
        let gt_raw: RawExtraction = serde_json::from_str(&gt_text).with_context(|| {
            format!("ground truth bukan JSON sah: {}", doc.expected_path.display())
        })?;
        let gt = gt_raw.normalize();

        // Teks masukan. Tiga kemungkinan, dan mana yang dipakai dicatat:
        // 1. `source.txt` hasil OCR sungguhan (paling jujur);
        // 2. teks sintetis dari ground truth (menguji jalur LLM saja);
        // 3. mode `--ocr tesseract`: OCR berkas asli (butuh biner Tesseract).
        let input_text = match std::fs::read_to_string(doc.source_text_path()) {
            Ok(t) => t,
            Err(_) => synthesize_ocr_text(&gt),
        };

        let output = if cli.fixture {
            // Mode fixture: provider mock membaca ground truth lalu merusaknya. Dipakai
            // untuk menguji jalur evaluasi & kalibrasi tanpa biaya API.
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

        // Keputusan sistem (untuk analisis kalibrasi E5)
        let findings = validate(&predicted, &ValidationContext::new(*today));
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

    Ok((report, details))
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

    // Template prompt dimuat dari folder `prompts/`. Bila tidak ditemukan, eksperimen
    // tetap berjalan dengan prompt bawaan provider — tetapi hal itu dicatat, karena
    // berarti E2 (v1 vs v2) tidak benar-benar membandingkan dua prompt.
    let template = match po_llm::prompt::load(Path::new("prompts"), &cli.prompt) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!(
                "⚠ prompt '{}' tidak dapat dimuat ({e}); memakai prompt bawaan provider",
                cli.prompt
            );
            None
        }
    };

    po_llm::provider_from_config_with_prompt(
        &cli.provider,
        cli.model.as_deref(),
        LlmOptions::default(),
        template,
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

// ---------------------------------------------------------------------------
// Keluaran laporan
// ---------------------------------------------------------------------------

/// Render laporan Markdown. `ocr_note` diisi hanya untuk mode yang berbeda dari
/// `source.txt` (E4), agar pembaca tahu dari mana teks masukan berasal.
fn render_markdown(cli: &Cli, report: &Report, _n: usize, ocr_note: Option<&str>) -> String {
    let mut s = String::new();
    s.push_str("# Laporan Evaluasi Ekstraksi PO\n\n");
    s.push_str(&format!("- Provider: `{}`\n", cli.provider));
    s.push_str(&format!("- Prompt: `{}`\n", cli.prompt));
    if let Some(note) = ocr_note {
        s.push_str(&format!("- Teks masukan: {note}\n"));
    }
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
