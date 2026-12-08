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
mod okr;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};
use clap::Parser;
use experiments::{Environment, Manifest, RunConfig, RunResult};
use metrics::{compare, generalize_field_path, Outcome, Report, Value};
use po_core::confidence::Decision;
use po_core::schema::{NormalizedPo, RawExtraction};
use po_core::validate::{validate, ValidationContext, ValidationSummary};
use po_llm::{mock::MockProvider, LlmOptions, LlmProvider};

#[derive(Parser, Debug)]
#[command(
    name = "eval",
    version,
    about = "Ukur akurasi ekstraksi PO terhadap ground truth (BAB 5)",
    long_about = "Tanpa subperintah = perilaku lama (satu percobaan E0 baseline).\n\
                  Subperintah: run | compare | calibrate | robustness | experiments.\n\
                  Semua opsi induk dapat ditulis sebelum maupun sesudah subperintah."
)]
struct Cli {
    /// Folder berisi dokumen (`PO-0001/expected.json`, ...).
    #[arg(long, default_value = "data/synthetic/documents", global = true)]
    dataset: PathBuf,

    /// `mock` (heuristik, tanpa API key) | `openai` | `gemini` | `groq`.
    #[arg(long, default_value = "mock", global = true)]
    provider: String,

    /// Nama model (default per provider).
    #[arg(long, global = true)]
    model: Option<String>,

    /// Mode fixture: pakai ground truth yang dirusak terkendali (menguji jalur evaluasi).
    #[arg(long, global = true)]
    fixture: bool,

    /// Peluang field dihilangkan pada mode fixture.
    #[arg(long, default_value_t = 0.10, global = true)]
    drop_field: f64,

    /// Peluang digit nominal berubah pada mode fixture.
    #[arg(long, default_value_t = 0.10, global = true)]
    digit_flip: f64,

    /// Batasi jumlah dokumen (untuk uji cepat / menghemat biaya API).
    #[arg(long, global = true)]
    limit: Option<usize>,

    /// Hanya evaluasi kategori tertentu (`digital`, `scan`, `photo`, `broken`).
    #[arg(long, global = true)]
    category: Option<String>,

    /// Versi prompt yang dipakai (`v1`|`v2`). Untuk E2 pakai `compare --prompts`.
    #[arg(long, default_value = "v2", global = true)]
    prompt: String,

    /// Sumber teks masukan untuk satu percobaan (E1/E4):
    /// - `auto` (default) — pakai `source.txt` bila ada, selain itu teks sintetis;
    /// - `synthetic` — selalu teks sintetis dari ground truth: mengukur jalur LLM saja;
    /// - `tesseract` — OCR berkas asli (butuh biner `tesseract`; lihat `okr::OCR_HINT`);
    /// - `tesseract-pre` — sama, ditambah preprocessing (grayscale→kontras→deskew→Otsu).
    ///
    /// Untuk membandingkan beberapa sumber sekaligus, pakai `compare --texts`.
    #[arg(long, default_value = "auto", global = true)]
    ocr: String,

    /// Toleransi nominal dalam rupiah.
    #[arg(long, default_value_t = 1.0, global = true)]
    tolerance: f64,

    /// Tanggal acuan aturan V2 (YYYY-MM-DD). Default: 2026-12-02 (tetap, agar hasil
    /// dapat direproduksi kapan pun dijalankan).
    #[arg(long, default_value = "2026-12-02", global = true)]
    today: String,

    /// Matikan validasi V1–V8 (kondisi kontrol E5). Tanpa bendera ini validasi aktif.
    ///
    /// Memakai `--no-validate` (bukan `--validate false`) karena clap 4 menolak
    /// `action = Set` pada argumen `bool` biasa; `SetFalse` adalah bentuk yang sah.
    #[arg(long, default_value_t = false, action = clap::ArgAction::SetFalse, global = true)]
    no_validate: bool,

    /// Jalur masukan untuk E4: `teks` (OCR→LLM, default) atau `gambar` (multimodal langsung).
    #[arg(long, default_value = "teks", global = true)]
    input: String,

    /// Ambang auto-accept (E6 kalibrasi). Default 0.85 = nilai sistem.
    #[arg(long, default_value_t = 0.85, global = true)]
    auto_accept: f64,

    /// Ambang tolak (skor di bawah ini → `Reject`). Default 0.60 = nilai sistem.
    #[arg(long, default_value_t = 0.60, global = true)]
    reject: f64,

    /// Folder keluaran laporan.
    #[arg(long, default_value = "eval", global = true)]
    out: PathBuf,

    /// Subperintah opsional. Tanpa subperintah, `eval` menjalankan satu percobaan (E1).
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
enum Command {
    /// Satu percobaan baseline (disebut E0; E1 = kualitas OCR) + manifest.
    Run,
    /// Bandingkan beberapa konfigurasi: E2 prompt, E3 model, E4 sumber teks, E5 validasi.
    Compare {
        /// Daftar versi prompt, mis. `v1,v2` (E2).
        #[arg(long, value_delimiter = ',')]
        prompts: Option<Vec<String>>,

        /// Daftar model, mis. `gpt-4o-mini,gpt-4o` (E3).
        #[arg(long, value_delimiter = ',')]
        models: Option<Vec<String>>,

        /// Daftar sumber teks, mis. `synthetic,tesseract` (E1/E4). `tesseract` butuh biner.
        ///
        /// Dinamai `--texts` (bukan `--ocr`) karena `--ocr` global sudah berarti satu mode
        /// teks; nama berbeda mencegah salah tulis yang diam-diam mengabaikan percobaan.
        #[arg(long, value_delimiter = ',')]
        texts: Option<Vec<String>>,

        /// Daftar status validasi, mis. `off,on` (E5).
        #[arg(long, value_delimiter = ',')]
        validate: Option<Vec<String>>,

        /// Daftar jalur masukan, mis. `teks,gambar` (E4 multimodal).
        #[arg(long, value_delimiter = ',')]
        inputs: Option<Vec<String>>,
    },
    /// Kalibrasi ambang keyakinan (E6): sapu nilai ambang, ukur presisi auto-accept.
    Calibrate {
        /// Ambang yang dicoba, dipisah koma. Default: sapuan 0.70–0.95.
        #[arg(long, value_delimiter = ',')]
        thresholds: Option<Vec<f64>>,
    },
    /// Uji ketahanan berkas (E6b) — tidak memanggil LLM.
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
    cli.check_input()?;

    match &cli.command {
        Some(Command::Calibrate { thresholds }) => return cmd_calibrate(&cli, thresholds).await,
        Some(Command::Robustness) => return cmd_robustness(&cli),
        Some(Command::Experiments) => return cmd_experiments(&cli),
        Some(Command::Compare {
            prompts,
            models,
            texts,
            validate,
            inputs,
        }) => return cmd_compare(&cli, prompts, models, texts, validate, inputs).await,
        Some(Command::Run) | None => {}
    }

    // ---- perilaku lama: satu percobaan baseline (E0) ----
    let today = parse_today(&cli)?;
    let docs = load_docs(&cli)?;
    let thresholds = cli.thresholds();
    let provider = build_provider(&cli)?;

    let cfg = RunConfig {
        code: "E0".into(),
        label: format!(
            "baseline provider={}, prompt={}, masukan={}",
            cli.provider, cli.prompt, cli.ocr
        ),
        provider: cli.provider.clone(),
        model: provider.model().to_string(),
        prompt: cli.prompt.clone(),
        ocr: cli.ocr.clone(),
        mode: if cli.fixture {
            "fixture".into()
        } else {
            "real".into()
        },
    };
    let env = Environment::detect(&cli.prompt).await;
    let started = Local::now();

    // Baseline selalu memakai validasi aktif, apa pun bendera E5 yang diberikan.
    // `..cli` memindahkan seluruh `cli` ke `baseline`, sehingga `cli` tidak boleh dipakai
    // lagi sesudahnya. Karena itu salinan eksplisit (bukan struct update) yang dipakai —
    // `cli` masih dibutuhkan di bawah untuk `out`, `dataset`, dan `render_markdown`.
    let mut baseline = cli_salinan(&cli);
    baseline.no_validate = false;
    let (report, details, usage) =
        run_all(&baseline, &docs, provider.as_ref(), &today, thresholds).await?;
    let finish = Local::now();

    // ---- keluaran utama (nama berkas tetap seperti sebelumnya) ----
    std::fs::create_dir_all(&cli.out)?;
    let md = render_markdown(&cli, &report, docs.len(), None);
    let report_path = cli.out.join("report.md");
    std::fs::write(&report_path, md)?;
    std::fs::write(cli.out.join("metrics.csv"), render_csv(&report))?;
    std::fs::write(cli.out.join("details.csv"), details.join("\n") + "\n")?;

    // ---- manifest percobaan (D2: dapat dilacak) ----
    let mut result = summarize(&report, &cfg);
    result.tokens_used = usage.tokens;
    result.mean_latency_ms = usage.mean_latency_ms(docs.len());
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

/// E1–E5 — jalankan beberapa konfigurasi lalu bandingkan.
///
/// Satu variabel per pemanggilan adalah aturan yang dijaga: menyapu prompt *dan* model
/// sekaligus membuat tabel hasil kali silang yang tidak bisa dipakai untuk menyimpulkan
/// pengaruh masing-masing.
async fn cmd_compare(
    cli: &Cli,
    prompts: &Option<Vec<String>>,
    models: &Option<Vec<String>>,
    ocr_modes: &Option<Vec<String>>,
    validate_modes: &Option<Vec<String>>,
    input_modes: &Option<Vec<String>>,
) -> Result<()> {
    let today = parse_today(cli)?;

    // Kode percobaan ditentukan oleh variabel mana yang disapu (E4 multimodal menang bila ada).
    let kode = if input_modes.is_some() {
        "E4"
    } else if validate_modes.is_some() {
        "E5"
    } else if prompts.is_some() {
        "E2"
    } else if models.is_some() {
        "E3"
    } else {
        "E4"
    };

    let docs = load_docs(cli)?;

    // Daftar percobaan = hasil kali silang variabel yang diminta.
    let prompt_list = prompts.clone().unwrap_or_else(|| vec!["v2".to_string()]);
    let model_list = models.clone().unwrap_or_else(|| vec![String::new()]);
    // `default` = pakai `--ocr` global apa adanya.
    let ocr_list = ocr_modes
        .clone()
        .unwrap_or_else(|| vec!["default".to_string()]);
    let validate_list = validate_modes
        .clone()
        .unwrap_or_else(|| vec!["on".to_string()]);
    let input_list = input_modes
        .clone()
        .unwrap_or_else(|| vec!["teks".to_string()]);

    if prompts.is_none()
        && models.is_none()
        && ocr_modes.is_none()
        && validate_modes.is_none()
        && input_modes.is_none()
    {
        anyhow::bail!(
            "tidak ada yang dibandingkan. Pilih minimal satu: --prompts v1,v2 \
             | --models a,b | --texts synthetic,tesseract | --validate off,on | \
             --inputs teks,gambar"
        );
    }

    let mut rows: Vec<RunResult> = Vec::new();
    let mut first_manifest_env = None;

    for prompt in &prompt_list {
        for model in &model_list {
            for ocr in &ocr_list {
                for validate_mode in &validate_list {
                    for input_mode in &input_list {
                        if ocr == "tesseract" || ocr == "on" || ocr == "tesseract-pre" {
                            let ok = std::process::Command::new("tesseract")
                                .arg("--version")
                                .output()
                                .map(|o| o.status.success())
                                .unwrap_or(false);
                            if !ok {
                                println!(
                                    "⊘ teks={ocr}: Tesseract tidak tersedia — percobaan dilewati.\
                             \n   {}",
                                    okr::OCR_HINT
                                );
                                // Dicatat sebagai baris eksplisit di tabel perbandingan, bukan
                                // dihilangkan diam-diam: pembaca harus tahu ada sel yang kosong.
                                rows.push(RunResult {
                            config: Some(RunConfig {
                                code: kode.to_string(),
                                label: format!("prompt={prompt}, teks={ocr} (dilewati: tanpa Tesseract)"),
                                provider: cli.provider.clone(),
                                // `model` adalah `&String` hasil iterasi `model_list`.
                                model: model.clone(),
                                prompt: prompt.clone(),
                                ocr: ocr.clone(),
                                mode: "skipped".into(),
                            }),
                            ..Default::default()
                        });
                                continue;
                            }
                        }

                        // `--texts` yang salah eja harus berhenti di sini, bukan menghasilkan
                        // "seluruh dokumen dilewati" yang tampak seperti masalah dataset.
                        if ocr != "default" {
                            cek_mode_teks(ocr)?;
                        }

                        let mut c = cli_salinan(cli);
                        c.model = if model.is_empty() {
                            None
                        } else {
                            Some(model.clone())
                        };
                        c.prompt = prompt.clone();
                        // `--ocr default` berarti "biarkan seperti yang diminta pengguna"; nilai lain
                        // menjadi mode teks masukan untuk percobaan ini (E4).
                        if ocr != "default" {
                            c.ocr = ocr.clone();
                        }
                        // E5: `off` = kondisi kontrol tanpa validasi.
                        c.no_validate = validate_mode == "off";
                        // E4: `gambar` = kirim berkas asli ke model vision, tanpa OCR sama sekali.
                        c.input = input_mode.clone();
                        c.check_input()?;

                        let provider = build_provider(&c)?;
                        println!(
                    "▶ prompt={prompt} model={} teks={ocr} validasi={validate_mode} masukan={input_mode}",
                    provider.model()
                );
                        let (report, _details, usage) =
                            run_all(&c, &docs, provider.as_ref(), &today, c.thresholds()).await?;

                        let cfg = RunConfig {
                    code: kode.to_string(),
                    label: format!(
                        "prompt={prompt}, model={}, masukan={input_mode}, teks={ocr}, validasi={validate_mode}",
                        provider.model()
                    ),
                    provider: c.provider.clone(),
                    model: provider.model().to_string(),
                    prompt: prompt.clone(),
                    ocr: ocr.clone(),
                    mode: if c.fixture { "fixture".into() } else { "real".into() },
                };

                        let mut r = summarize(&report, &cfg);
                        r.tokens_used = usage.tokens;
                        r.mean_latency_ms = usage.mean_latency_ms(docs.len());
                        rows.push(r);

                        if first_manifest_env.is_none() {
                            first_manifest_env = Some(Environment::detect(prompt).await);
                        }
                    }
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
    // Mode diambil dari baris pertama yang punya konfigurasi. `map(...).unwrap_or_default()`
    // di sini salah tipe: hasilnya `Option<RunConfig>`, bukan `RunConfig`.
    let mode_pertama = rows
        .iter()
        .find_map(|r| r.config.as_ref().map(|c| c.mode.clone()))
        .unwrap_or_else(|| "real".to_string());
    let mut warnings = env.warnings(&mode_pertama);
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

    // Salinan CSV untuk pembaca non-Rust (`tools/bab5/grafik.py`). Tanpa ini, grafik
    // perbandingan percobaan tidak punya sumber: keluaran biner `eval/metrics.csv`
    // hanya memuat metrik satu percobaan, sedangkan tabel di atas baru berbentuk
    // markdown. Isinya persis baris tabel — bukan angka baru.
    let mut csv = String::from(
        "percobaan,kode,provider,model,prompt,ocr,mode,dokumen,mikro_f1,\
         dokumen_tepat_persen,auto_accept_benar,auto_accept_total\n",
    );
    for r in &rows {
        let Some(cfg) = r.config.as_ref() else {
            continue;
        };
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{:.4},{:.1},{},{}\n",
            csv_cell(&cfg.label),
            csv_cell(&cfg.code),
            csv_cell(&cfg.provider),
            csv_cell(&cfg.model),
            csv_cell(&cfg.prompt),
            csv_cell(&cfg.ocr),
            csv_cell(&cfg.mode),
            r.documents,
            r.f1_micro,
            r.exact_rate() * 100.0,
            r.auto_accept_total.saturating_sub(r.auto_accept_wrong),
            r.auto_accept_total
        ));
    }
    std::fs::write(dir.join("comparison.csv"), csv)?;

    println!();
    print!("{}", experiments::comparison_table(&rows));
    println!("\nperbandingan: {}", cmp_path.display());
    Ok(())
}

/// Satu dokumen dalam sapuan ambang E6: skornya, apakah nilainya tepat, dan apakah
/// validasi memblokirnya.
///
/// Dulu ini `(f64, bool, bool)` — dua boolean posisional yang berpindah lewat tiga loop
/// berbeda. `(skor, benar, blocking)` dan `(skor, blocking, benar)` sama-sama lolos
/// kompilasi, dan justru perbedaan semacam itulah yang membuat presisi E6 sempat
/// bertentangan dengan E0. Struct kecil menghapus kemungkinan itu.
#[derive(Debug, Clone, Copy)]
struct DokumenKalibrasi {
    skor: f64,
    nilai_tepat: bool,
    ditolak_validasi: bool,
    /// Dokumen ini keluar dari provider `fixture` (ground truth dirusak). Dipakai hanya
    /// untuk memberi tahu pembaca berapa banyak data yang **memang** dipakai menguji
    /// ambang, bukan untuk mengubah hitungan.
    dirusak: bool,
}

/// Seberapa lebar rentang skor dokumen dalam satu percobaan kalibrasi.
///
/// **Mengapa ini ada.** Sapuan ambang hanya bermakna bila skor dokumen benar-benar
/// berbeda-beda: kalau semua dokumen mendarat di 0,87, maka setiap ambang ≤ 0,85
/// menghasilkan tabel yang identik, dan "presisi 100% pada semua ambang" bukan bukti
/// kalibrasi yang baik — itu bukti bahwa percobaannya tidak menguji apa pun.
/// Rentang < 0,05 dilaporkan sebagai peringatan, bukan disembunyikan.
#[derive(Debug, Clone, Copy)]
struct DayaPisah {
    terendah: f64,
    tertinggi: f64,
}

impl DayaPisah {
    fn lebar(&self) -> f64 {
        self.tertinggi - self.terendah
    }

    /// Ambang yang lebih rendah dari skor terendah tidak mengubah keputusan apa pun —
    /// berapa pun nilainya. Daftar ini yang membuat "tabel identik" terlihat.
    fn ambang_tak_berpengaruh(&self, kandidat: &[f64]) -> Vec<f64> {
        kandidat
            .iter()
            .copied()
            .filter(|t| *t < self.terendah)
            .collect()
    }
}

fn daya_pisah(data: &[DokumenKalibrasi]) -> Option<DayaPisah> {
    let terendah = data.iter().map(|d| d.skor).reduce(f64::min)?;
    let tertinggi = data.iter().map(|d| d.skor).reduce(f64::max)?;
    Some(DayaPisah {
        terendah,
        tertinggi,
    })
}

/// Berapa nilai skor **berbeda** yang muncul (dibulatkan 3 desimal, sama dengan presisi
/// yang ditampilkan laporan).
///
/// `daya_pisah` saja tidak cukup: rentang bisa lebar hanya karena satu dokumen liar,
/// sementara 199 dokumen lain bertumpuk di satu titik. Sapuan ambang pada data seperti
/// itu tetap hanya punya dua baris bermakna. Karena itu jumlah nilai unik ikut dilaporkan
/// dan dipakai memutuskan peringatan.
fn jumlah_skor_unik(data: &[DokumenKalibrasi]) -> usize {
    let mut v: Vec<i64> = data
        .iter()
        .map(|d| (d.skor * 1000.0).round() as i64)
        .collect();
    v.sort_unstable();
    v.dedup();
    v.len()
}

/// Teks peringatan daya pisah, dipakai **di terminal dan di laporan sekaligus**.
///
/// Dua tempat yang menulis peringatan sendiri-sendiri pasti menyimpang, dan pembaca
/// biasanya hanya melihat salah satunya. Satu fungsi berarti satu kalimat yang sama.
///
/// `None` bila data cukup menyebar, sehingga pemanggil tidak perlu menebak kapan
/// mencetak dan kapan tidak.
fn peringatan_daya_pisah(
    data: &[DokumenKalibrasi],
    kandidat: &[f64],
    dirusak: bool,
) -> Option<String> {
    let dp = daya_pisah(data)?;
    let unik = jumlah_skor_unik(data);
    let tak = dp.ambang_tak_berpengaruh(kandidat);

    // Dua gejala yang mirip di tabel tetapi berbeda artinya:
    //  (a) skor **bertumpuk** — hanya sedikit nilai berbeda, sehingga hampir semua ambang
    //      memberi keputusan yang sama. Ini masalah data/percobaan.
    //  (b) skor **menyebar** — setiap ambang benar-benar membelah data. Ambang yang lebih
    //      rendah dari skor terendah memang tidak berpengaruh, tetapi itu bukan cacat:
    //      tidak ada dokumen di bawahnya untuk dibelah.
    // Menyamakan keduanya pernah menghasilkan kalimat "barisnya identik" untuk tabel yang
    // barisnya jelas berbeda.
    let bertumpuk = dp.lebar() < 0.05 || unik < 5;

    if bertumpuk {
        let mut t = format!(
            "Skor dokumen hanya mencakup {:.3}–{:.3} (lebar {:.3}), dengan {} nilai berbeda \n\
             dari {} dokumen. {} dari {} ambang yang disapu berada **di bawah skor terendah**, \n\
             sehingga barisnya identik bukan karena kalibrasi berhasil, melainkan karena ambang \n\
             itu tidak pernah membelah data.\n",
            dp.terendah,
            dp.tertinggi,
            dp.lebar(),
            unik,
            data.len(),
            tak.len(),
            kandidat.len()
        );
        if dirusak {
            // Bila `--fixture` sudah dipakai tetapi skor tetap bertumpuk, penyebabnya bukan
            // data — melainkan perusakan yang tidak sampai ke jalur penilaian. Itu masalah
            // kode, dan pembaca berhak tahu bedanya.
            t.push_str(
                "\nPercobaan ini **sudah** memakai `--fixture`; skor yang tetap bertumpuk berarti \n\
                 perusakan tidak sampai ke jalur penilaian (skor dihitung dari temuan validasi \n\
                 atas hasil ekstraksi), bukan berarti datanya terlalu bersih.\n",
            );
        } else {
            t.push_str(
                "\nUntuk ambang yang bermakna, percobaan harus memuat dokumen dengan skor rendah \n\
                 (mis. lewat `--fixture` yang merusak hasil, atau OCR sungguhan pada kategori \n\
                 scan/foto) sehingga ada dokumen di kedua sisi ambang.\n",
            );
        }
        return Some(t);
    }

    // Skor menyebar: yang perlu dicatat hanya dua hal yang bisa menyesatkan pembaca tabel.
    let mut catatan: Vec<String> = Vec::new();
    if let (Some(&tertinggi), Some(titik)) = (
        kandidat.last(),
        kandidat.last().copied().map(|t| sapu_ambang(data, t)),
    ) {
        if titik.auto_accept == 0 {
            catatan.push(format!(
                "Ambang tertinggi yang disapu ({tertinggi:.2}) tidak menerima satu dokumen pun; \n\
                 seluruh auto-accept berasal dari ambang di bawahnya. Baris 0 di ujung tabel \n\
                 berarti dokumen terbaik pun belum mencapai ambang itu, bukan berarti tidak ada \n\
                 dokumen."
            ));
        }
    }
    if !tak.is_empty() {
        catatan.push(format!(
            "Ambang {:?} berada di bawah skor terendah {:.3}: seluruh dokumen lolos ambang itu,\n\
             sehingga barisnya sama satu sama lain. Itu wajar pada data yang menyebar — tidak \n\
             ada dokumen di bawah ambang itu untuk dibelah, dan itu bukan tanda kalibrasi gagal.",
            tak, dp.terendah
        ));
    }
    if catatan.is_empty() {
        return None;
    }
    Some(format!(
        "Skor dokumen menyebar {:.3}–{:.3} (lebar {:.3}), {} nilai berbeda dari {} dokumen.\n\n{}\n",
        dp.terendah,
        dp.tertinggi,
        dp.lebar(),
        unik,
        data.len(),
        catatan.join("\n\n")
    ))
}

/// Hasil sapuan satu ambang. Dipakai untuk tabel, untuk ringkasan `bab5-ringkas`, dan
/// untuk memilih ambang terbaik — satu perhitungan, bukan tiga.
#[derive(Debug, Clone, Copy)]
struct TitikAmbang {
    ambang: f64,
    auto_accept: usize,
    salah_terima: usize,
    ditolak: usize,
    review: usize,
}

impl TitikAmbang {
    fn presisi(&self) -> f64 {
        if self.auto_accept == 0 {
            0.0
        } else {
            (self.auto_accept - self.salah_terima) as f64 / self.auto_accept as f64
        }
    }
}

/// Sapu satu ambang: dokumen yang **ditolak validasi tidak pernah** masuk auto-accept.
///
/// Aturan ini sama dengan `run_all`, dan itu intinya: pengukuran harus memakai keputusan
/// yang sama dengan sistem yang diukur.
fn sapu_ambang(data: &[DokumenKalibrasi], ambang: f64) -> TitikAmbang {
    let ditolak = data.iter().filter(|d| d.ditolak_validasi).count();
    let auto: Vec<&DokumenKalibrasi> = data
        .iter()
        .filter(|d| !d.ditolak_validasi && d.skor >= ambang)
        .collect();
    let salah_terima = auto.iter().filter(|d| !d.nilai_tepat).count();
    TitikAmbang {
        ambang,
        auto_accept: auto.len(),
        salah_terima,
        ditolak,
        review: data.len() - auto.len() - ditolak,
    }
}

/// Ambang terbaik menurut kriteria yang ditulis lebih dulu (presisi, lalu jumlah
/// auto-accept). Ambang tanpa satu pun auto-accept dilewati: presisi 0% dengan nol
/// dokumen bukan titik operasi, dan memilihnya akan membuat ringkasan berbunyi
/// "ambang 0.90 → 0/54, presisi 0%".
fn ambang_terbaik(data: &[DokumenKalibrasi], kandidat: &[f64]) -> Option<TitikAmbang> {
    let mut terbaik: Option<TitikAmbang> = None;
    for &t in kandidat {
        let titik = sapu_ambang(data, t);
        if titik.auto_accept == 0 {
            continue;
        }
        let lebih_baik = match terbaik {
            None => true,
            Some(lama) => {
                titik.presisi() > lama.presisi()
                    || (titik.presisi() == lama.presisi() && titik.auto_accept > lama.auto_accept)
            }
        };
        if lebih_baik {
            terbaik = Some(titik);
        }
    }
    terbaik
}

/// Bungkus satu sel CSV: label percobaan memuat koma (`baseline provider=mock, prompt=v2`),
/// sehingga tanpa kutip ganda tabel perbandingan akan bergeser satu kolom.
fn csv_cell(teks: &str) -> String {
    format!("\"{}\"", teks.replace('"', "\"\""))
}

/// E6 (kalibrasi) — sapu ambang keyakinan dan ukur presisi auto-accept.
///
/// ## Yang diukur
///
/// Untuk setiap ambang `t`: dari seluruh dokumen, berapa yang diterima otomatis
/// (skor dokumen ≥ t tanpa temuan kritis), dan berapa di antaranya yang **ternyata salah**
/// pada field kritis. Metrik intinya bukan "akurasi" melainkan **presisi auto-accept**:
/// dari sekian dokumen yang sistem putuskan tanpa manusia, berapa persen benar.
///
/// ## Mengapa harus satu jalur dengan produksi
///
/// Hitungan ini memakai `po_core::confidence::score_document_fields` — fungsi yang sama
/// dengan `pipeline::analyze_output`. Menghitung dengan rumus sendiri akan menghasilkan tabel
/// kalibrasi yang bukan menggambarkan sistem.
///
/// ## Cara membaca hasilnya
///
/// - ambang rendah → banyak auto-accept (hemat kerja operator) tetapi risiko salah tinggi;
/// - ambang tinggi → aman tetapi semua masuk antrean review (tidak ada penghematan).
/// Titik pilihannya **bukan** yang presisinya 100%, melainkan yang memaksimalkan
/// `auto_accept x presisi` — tuliskan kriteria itu di BAB 5 sebelum melihat hasilnya.
async fn cmd_calibrate(cli: &Cli, kandidat: &Option<Vec<f64>>) -> Result<()> {
    if cli.input == "gambar" {
        anyhow::bail!(
            "kalibrasi memakai jalur teks: skor keyakinan dihitung dari temuan validasi atas \
             PO hasil ekstraksi, dan jalur multimodal tidak menghasilkan CER yang bisa dipakai \
             menilai teks. Jalankan `compare --input teks,gambar` untuk E4, lalu kalibrasi \
             terpisah pada jalur teks."
        );
    }
    if !cli.cli_validate() {
        anyhow::bail!(
            "kalibrasi dengan --no-validate tidak bermakna: ambang keyakinan dipakai untuk \
             memutuskan auto-accept, dan tanpa validasi keputusan itu tidak mencerminkan sistem."
        );
    }
    let today = parse_today(cli)?;
    let docs = load_docs(cli)?;
    let provider = build_provider(cli)?;

    // Sapuan default 0.70–0.95 langkah 0.05.
    let kandidat: Vec<f64> = kandidat
        .clone()
        .unwrap_or_else(|| (0..=5).map(|i| 0.70 + 0.05 * i as f64).collect());

    println!("provider : {}", provider.name());
    println!("model    : {}", provider.model());
    println!("dokumen  : {}", docs.len());
    println!("ambang   : {kandidat:?}\n");

    // Kumpulkan (skor dokumen, status benar?) sekali saja — menyapu ambang di atas data
    // yang sama jauh lebih murah daripada mengulang pemanggilan LLM per ambang.
    let scratch = ocr_scratch(cli);
    if scratch.exists() {
        let _ = std::fs::remove_dir_all(&scratch);
    }

    let mut data: Vec<DokumenKalibrasi> = Vec::new();
    for doc in &docs {
        let gt_text = std::fs::read_to_string(&doc.expected_path)
            .with_context(|| format!("gagal membaca {}", doc.expected_path.display()))?;
        let gt_raw: RawExtraction = serde_json::from_str(&gt_text).with_context(|| {
            format!(
                "ground truth bukan JSON sah: {}",
                doc.expected_path.display()
            )
        })?;
        let gt = gt_raw.normalize();

        let input_text = input_text_for(doc, &gt, &cli.ocr, &scratch).await?;

        // Mode fixture dibuat **per dokumen** (`with_fixture_dir` membaca `expected.json`
        // di folder dokumen itu). Sebelumnya cabang ini hanya ada di percobaan baseline,
        // sehingga `calibrate --fixture` diam-diam memakai provider mock biasa dan
        // menghasilkan skor yang sama rapatnya dengan E6 tanpa fixture — persis kesalahan
        // yang ingin dihindari: percobaan yang tampak berjalan padahal tidak menguji apa pun.
        let keluaran = if cli.fixture {
            MockProvider::with_fixture_doc(
                &doc.dir,
                po_llm::mock::Perturbation {
                    drop_field: cli.drop_field,
                    digit_flip: cli.digit_flip,
                    drop_unit: 0.2,
                },
            )
            .extract(&input_text)
            .await
        } else {
            provider.extract(&input_text).await
        };

        // Satu dokumen gagal TIDAK boleh menghentikan seluruh sapuan ambang: kalibrasi
        // dengan satu berkas rusak akan kehilangan seluruh data yang sudah dikumpulkan.
        let output = match keluaran {
            Ok(o) => o,
            Err(e) => {
                eprintln!("  {} dilewati: provider gagal ({e})", doc.id);
                continue;
            }
        };
        let predicted = match po_core::schema::parse_llm_json(&output.raw) {
            Ok(raw) => raw.normalize(),
            Err(e) => {
                eprintln!("{}: JSON tidak valid ({e})", doc.id);
                RawExtraction::default().normalize()
            }
        };

        let findings = validate(&predicted, &ValidationContext::new(today));
        let thresholds = cli.thresholds();
        let scores =
            po_core::confidence::score_document_fields(&predicted, &findings, None, thresholds);
        let overall = po_core::confidence::document_score(
            &scores
                .iter()
                .map(|(p, s)| (p.as_str(), s.clone()))
                .collect::<Vec<_>>(),
        );

        // `benar` = keputusan auto-accept pada ambang ini menghasilkan PO yang *nilainya*
        // tepat di field kritis. Sebelumnya di sini dipakai syarat "tidak ada temuan
        // kritis", yang membuat setiap PO dengan temuan validasi dihitung salah — termasuk
        // yang hanya kelebihan spasi pada nama supplier. Akibatnya presisi auto-accept E6
        // tidak sebanding dengan F1 pada tabel yang sama, dan ambang optimal bisa salah.
        // Temuan kritis tetap relevan, tetapi tempatnya di E5 (kebocoran), bukan di sini.
        let fields = compare_documents(&predicted, &gt, cli.tolerance);
        let kritis_salah = fields.iter().any(|(field, _, _, outcome)| {
            *outcome != Outcome::TruePositive
                && *outcome != Outcome::TrueNegative
                && po_core::confidence::is_critical_field(field)
        });
        let benar = !kritis_salah;

        // `blocking` = dokumen ini akan **ditolak** oleh validasi, apa pun skornya.
        // Tanpa ini, sapuan ambang menghitung dokumen yang di pipeline sungguhan
        // langsung ditolak sebagai "auto-accept", sehingga presisi E6 tidak sebanding
        // dengan presisi auto-accept di E0 (28/28) pada dokumen yang sama.
        let blocking = ValidationSummary::from_findings(&findings).is_blocking();

        data.push(DokumenKalibrasi {
            skor: overall,
            nilai_tepat: benar,
            ditolak_validasi: blocking,
            dirusak: cli.fixture,
        });
        let status = match (blocking, benar) {
            (true, _) => "ditolak validasi",
            (false, true) => "benar",
            (false, false) => "ADA SELISIH",
        };
        println!("  {} skor {:.3} · {status}", doc.id, overall);
    }

    // Sapu ambang.
    let mut baris = String::from(
        "| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |\n\
         |---:|---:|---:|---:|---:|---:|\n",
    );
    let skor_terendah = data.iter().map(|d| d.skor).reduce(f64::min);
    println!();
    println!("| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |");
    println!("|---:|---:|---:|---:|---:|---:|");

    for &t in &kandidat {
        let titik = sapu_ambang(&data, t);
        println!(
            "| {:.2} | {} | {:.1}% | {} | {} | {} |",
            titik.ambang,
            titik.auto_accept,
            titik.presisi() * 100.0,
            titik.salah_terima,
            titik.ditolak,
            titik.review
        );
        baris.push_str(&format!(
            "| {:.2} | {} | {:.1}% | {} | {} | {} |\n",
            titik.ambang,
            titik.auto_accept,
            titik.presisi() * 100.0,
            titik.salah_terima,
            titik.ditolak,
            titik.review
        ));
    }
    // Rentang skor dokumen. Tanpa ini, "ambang 0,85 → 200/200 auto-accept" tidak bisa
    // ditafsirkan: kalau semua dokumen berada di 0,87, kesimpulannya berbeda dari kalau
    // semuanya 1,00 — dan pembaca tidak punya cara mengetahuinya.
    let n_tolak_total = data.iter().filter(|d| d.ditolak_validasi).count();
    if let (Some(min), Some(max)) = (
        data.iter().map(|d| d.skor).reduce(f64::min),
        data.iter().map(|d| d.skor).reduce(f64::max),
    ) {
        let di_bawah_satu = data.iter().filter(|d| d.skor < 1.0).count();
        println!(
            "\nskor dokumen: {min:.3} – {max:.3} ({di_bawah_satu} dari {} di bawah 1,000, \
             {} nilai berbeda)",
            data.len(),
            jumlah_skor_unik(&data)
        );
    }
    // Nol dokumen bukan "tidak ada dokumen lagi", melainkan tanda setiap dokumen gagal
    // diproses. Dulu hal ini hanya terlihat sebagai tabel berisi nol di semua baris.
    if data.is_empty() {
        println!(
            "\n⚠ tidak satu pun dokumen berhasil dinilai ({} dimuat). Lihat pesan galat di atas.",
            docs.len()
        );
    }
    let peringatan = peringatan_daya_pisah(&data, &kandidat, cli.fixture);
    if let Some(p) = &peringatan {
        // Ditandai "⚠" agar tidak tenggelam di antara baris tabel.
        println!("\n⚠ daya pisah rendah: {}", p.trim());
    }
    if n_tolak_total > 0 {
        baris.push_str(&format!(
            "\nDokumen yang ditolak validasi (temuan kritis) tidak pernah masuk hitungan \n\
             auto-accept, berapa pun ambangnya: {n_tolak_total} dari {} dokumen.\n",
            data.len()
        ));
    }

    // Manifest ringkas: tanpa ini, tabel kalibrasi tidak dapat dilacak ke konfigurasi yang
    // menghasilkannya (tanggal, model, ambang) — persis masalah yang dicegah harness D2.
    let dir = cli.out.join("experiments").join("e6-calibrate");
    std::fs::create_dir_all(&dir)?;
    // Kode percobaan dibedakan: E6 memakai teks sintetis (skor rapat), E6b memakai data
    // dirusak (skor menyebar). Keduanya berbagi perintah yang sama, dan tanpa pembeda ini
    // dua percobaan berbeda tampil sebagai dua baris `E6` yang sama di rekap BAB 5.
    let kode = if cli.fixture { "E6b" } else { "E6" };
    let cfg = RunConfig {
        code: kode.into(),
        label: if cli.fixture {
            format!(
                "kalibrasi fixture provider={}, model={}, drop {:.0}%/flip {:.0}%",
                provider.name(),
                provider.model(),
                cli.drop_field * 100.0,
                cli.digit_flip * 100.0
            )
        } else {
            format!(
                "kalibrasi provider={}, model={}, masukan={}",
                provider.name(),
                provider.model(),
                cli.ocr
            )
        },
        provider: cli.provider.clone(),
        model: provider.model().to_string(),
        prompt: cli.prompt.clone(),
        ocr: cli.ocr.clone(),
        mode: if cli.fixture {
            "fixture".into()
        } else {
            "calibrate".into()
        },
    };
    let manifest = Manifest {
        code: cfg.code.clone(),
        label: cfg.label.clone(),
        started_at: Local::now().to_rfc3339(),
        finished_at: Local::now().to_rfc3339(),
        dataset: cli.dataset.display().to_string(),
        documents: data.len(),
        config: cfg.clone(),
        environment: Environment::detect(&cli.prompt).await,
        // `RunResult` di sini hanya membawa jumlah dokumen; angka presisi per ambang
        // ada di `report.md` karena satu percobaan menghasilkan banyak baris.
        result: RunResult {
            config: Some(cfg),
            documents: data.len(),
            ..Default::default()
        },
        warnings: {
            let mut w = vec![
                "Angka kalibrasi ada di report.md; manifest ini hanya merekam konfigurasi.".into(),
            ];
            // Konfigurasi fixture **wajib** tercatat: tanpa itu, dua percobaan dengan label
            // sama (E6) tidak bisa dibedakan mana yang memakai data dirusak.
            if cli.fixture {
                w.push(format!(
                    "Mode fixture: ground truth dirusak (drop_field {:.0}%, digit_flip {:.0}%).",
                    cli.drop_field * 100.0,
                    cli.digit_flip * 100.0
                ));
            }
            if let Some(dp) = daya_pisah(&data) {
                w.push(format!(
                    "Daya pisah: skor {:.3}–{:.3} (lebar {:.3}), {} nilai berbeda dari {} dokumen.",
                    dp.terendah,
                    dp.tertinggi,
                    dp.lebar(),
                    jumlah_skor_unik(&data),
                    data.len()
                ));
            }
            w
        },
    };
    if let Err(e) =
        experiments::write_outputs(&dir, &manifest, std::slice::from_ref(&manifest.result))
    {
        eprintln!("⚠ gagal menulis manifest kalibrasi: {e}");
    }

    // `write_outputs` menulis laporan bertabel satu baris (bentuk untuk percobaan biasa).
    // Untuk kalibrasi, bagian "Hasil" diganti tabel sapuan ambang — satu percobaan di sini
    // menghasilkan banyak baris, satu per ambang. Bagian konfigurasi & lingkungan dari
    // harness dipertahankan supaya laporan tetap dapat dilacak.
    let laporan = dir.join("report.md");
    // Bila harness gagal menulis laporan, tetap tulis versi minimal — laporan kalibrasi
    // adalah keluaran utama E6, bukan pelengkap.
    let dasar = std::fs::read_to_string(&laporan).unwrap_or_else(|_| {
        format!(
            "# Percobaan {kode} — kalibrasi\n\nProvider `{}`, model `{}`, {} dokumen.\n",
            provider.name(),
            provider.model(),
            data.len()
        )
    });
    let potong = dasar.find("\n## Hasil").unwrap_or(dasar.len());
    let mut report = dasar[..potong].to_string();
    report.push_str("\n## Hasil — sapuan ambang\n\n");
    report.push_str(&format!(
        "Provider `{}`, model `{}`, {} dokumen, teks masukan `{}`.\n\n",
        provider.name(),
        provider.model(),
        data.len(),
        cli.ocr
    ));
    // Ringkasan satu baris untuk tabel rekap BAB 5. Kriteria sama dengan tabel di atas
    // dan dengan saran di bagian "Cara memilih ambang": presisi dulu, lalu jumlah
    // auto-accept. Dihitung oleh fungsi yang sama — bukan loop kedua yang bisa menyimpang.
    let ringkas = match ambang_terbaik(&data, &kandidat) {
        Some(titik) => format!(
            "Sapuan ambang: ambang {:.2} → {}/{} dokumen auto-accept, presisi {:.1}%",
            titik.ambang,
            titik.auto_accept,
            data.len(),
            titik.presisi() * 100.0
        ),
        None => format!("Sapuan ambang: {} nilai diuji", kandidat.len()),
    };
    // Ditulis sebagai kutipan supaya tidak terbaca sebagai bagian tabel ambang.
    report.push_str(&format!("\n> bab5-ringkas: {ringkas}\n"));
    // Skor terendah ikut ditulis: "200/200 auto-accept" baru bermakna bila diketahui
    // seberapa jauh jarak dokumen terlemah dari ambang. Diletakkan satu baris di bawah
    // ringkasan agar tidak terpisah dari konteksnya.
    if let Some(min) = skor_terendah {
        let di_bawah = data.iter().filter(|d| d.skor < 1.0).count();
        report.push_str(&format!(
            "> skor-dokumen: terendah {min:.3}, maksimum {:.3}, {} dari {} di bawah 1,000\n",
            data.iter().map(|d| d.skor).reduce(f64::max).unwrap_or(min),
            di_bawah,
            data.len()
        ));
    }
    report.push_str(&baris);
    if let Some(p) = &peringatan {
        // Setiap baris dikutip (`>`) supaya tidak terbaca sebagai bagian tabel ambang.
        report.push_str("\n> **Peringatan daya pisah.** ");
        for (i, line) in p.lines().enumerate() {
            if i > 0 {
                report.push_str("\n> ");
            }
            report.push_str(line);
        }
        report.push('\n');
    }
    if n_tolak_total > 0 {
        report.push_str(&format!(
            "\nKolom **Ditolak validasi** berisi dokumen yang punya temuan kritis, sehingga\n\
             pipeline menolaknya sebelum sempat auto-accept ({n_tolak_total} dokumen pada\n\
             percobaan ini). Dokumen itu tidak masuk hitungan presisi: presisinya adalah\n\
             presisi *di antara yang benar-benar lolos*, bukan di antara seluruh dokumen.\n"
        ));
    }
    report.push_str(
        "\n## Cara memilih ambang\n\n\
         Kriteria dipilih **sebelum** melihat hasil, mis. \"presisi ≥ 98% dengan auto-accept \
         maksimum\". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti \
         sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak \
         menjawab tujuan penelitian. Kolom \"Salah terima\" adalah risiko yang harus \
         dilaporkan apa adanya.\n",
    );
    std::fs::write(&laporan, report)?;
    println!("\nlaporan: {}", dir.join("report.md").display());
    Ok(())
}

/// E6b — uji ketahanan berkas tanpa memanggil LLM.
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
        Kasus {
            nama: "pdf normal 200 KB",
            data: pdf(200 * 1024),
            harap: "accepted",
        },
        Kasus {
            nama: "png 300 KB",
            data: png(300 * 1024),
            harap: "accepted",
        },
        Kasus {
            nama: "jpeg 150 KB",
            data: jpeg(150 * 1024),
            harap: "accepted",
        },
        Kasus {
            nama: "berkas kosong",
            data: Vec::new(),
            harap: "rejected",
        },
        Kasus {
            nama: "berkas 25 MB",
            data: vec![0u8; MAX_FILE_BYTES + 1024],
            harap: "rejected",
        },
        Kasus {
            nama: "docx (bukan gambar)",
            data: b"PK\x03\x04".to_vec(),
            harap: "rejected",
        },
        Kasus {
            nama: "pdf terenkripsi",
            data: terenkripsi,
            harap: "rejected",
        },
    ];

    println!("# Uji ketahanan berkas (E6b)\n");
    println!("| Kasus | Kode | Hasil | Sesuai harapan |");
    println!("|---|---|---|---|");

    let mut gagal = 0usize;
    let mut baris_md =
        String::from("| Kasus | Kode | Pesan/peringatan | Sesuai harapan |\n|---|---|---|---|\n");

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
            if pesan.is_empty() {
                "—".into()
            } else {
                pesan
            },
            if sesuai { "✔" } else { "✘" }
        ));
    }

    let dir = cli.out.join("experiments").join("e6-robustness");
    std::fs::create_dir_all(&dir)?;
    let md = format!(
        "# E6b — Uji ketahanan berkas\n\n{} kasus, {} tidak sesuai harapan.\n\n{}",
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

    let mut md = String::from("# Ringkasan seluruh percobaan\n\n");
    md.push_str(
        "Dihasilkan oleh `eval experiments` dari manifest di folder ini. Setiap baris dapat \
         dilacak kembali ke `manifest.json` di subfoldernya.\n\n",
    );
    md.push_str(
        "| Percobaan | Kode | F1 mikro | Dokumen tepat | Presisi auto-accept | Dokumen |\n",
    );
    md.push_str("|---|---|---|---|---|---:|\n");

    let mut jumlah_baris = 0usize;
    for e in entries {
        let path = e.join("manifest.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<Manifest>(&text) else {
            eprintln!("⚠ manifest tidak terbaca: {}", path.display());
            continue;
        };
        jumlah_baris += 1;

        // Manifest E6 (kalibrasi) hanya merekam konfigurasi — satu percobaan menghasilkan
        // banyak baris, satu per ambang. Mencetak F1 0.000 untuk baris itu akan terbaca
        // sebagai "model gagal total", padahal angkanya ada di report.md E6.
        let mode = m
            .result
            .config
            .as_ref()
            .map(|c| c.mode.as_str())
            .unwrap_or("");
        let baris = if m.code == "E6" || mode == "calibrate" {
            format!("| {} | {} | — | — | — | {} |", m.label, m.code, m.documents)
        } else if mode == "skipped" {
            // Percobaan yang dilewati (mis. tanpa Tesseract) juga bukan F1 0.000.
            format!(
                "| {} | {} | dilewati | — | — | {} |",
                m.label, m.code, m.documents
            )
        } else {
            format!(
                "| {} | {} | {:.3} | {:.1}% | {} | {} |",
                m.label,
                m.code,
                m.result.f1_micro,
                m.result.exact_rate() * 100.0,
                m.result
                    .auto_accept_precision
                    .map(|p| format!("{p:.3}"))
                    .unwrap_or_else(|| "—".into()),
                m.documents
            )
        };
        md.push_str(&baris);
        md.push('\n');
    }

    if jumlah_baris == 0 {
        anyhow::bail!("tidak ada manifest.json yang terbaca di {}", dir.display());
    }

    // Peringatan dari manifest dikumpulkan: inilah bahan "batasan penelitian" di BAB 5,
    // dan peringatan yang sama berulang di setiap percobaan cukup ditulis sekali.
    let mut unik: Vec<String> = Vec::new();
    for e in std::fs::read_dir(&dir)?.flatten() {
        let path = e.path().join("manifest.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<Manifest>(&text) else {
            continue;
        };
        for w in m.warnings {
            if !unik.contains(&w) {
                unik.push(w);
            }
        }
    }
    if !unik.is_empty() {
        md.push_str("\n## Peringatan yang harus dibawa ke BAB 5\n\n");
        for w in &unik {
            md.push_str(&format!("- {w}\n"));
        }
    }

    let out = dir.join("summary.md");
    std::fs::write(&out, &md)?;
    print!("{md}");
    println!();
    println!("ringkasan: {}", out.display());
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

impl Cli {
    /// Mode masukan yang sah. Ditulis sebagai daftar agar pesan galat menyebut pilihannya
    /// (clap tidak bisa memvalidasi nilai `String` bebas tanpa `ValueEnum`).
    const INPUT_MODES: [&'static str; 2] = ["teks", "gambar"];

    /// Periksa `--input` di awal, sebelum biaya API dikeluarkan.
    fn check_input(&self) -> Result<()> {
        if Self::INPUT_MODES.contains(&self.input.as_str()) {
            Ok(())
        } else {
            anyhow::bail!(
                "--input '{}' tidak dikenal (pilihan: {})",
                self.input,
                Self::INPUT_MODES.join(" | ")
            )
        }
    }

    /// Validasi V1–V8 aktif? `--no-validate` membalik default ini (E5).
    fn cli_validate(&self) -> bool {
        !self.no_validate
    }

    /// Ambang keyakinan dari argumen. Nilainya divalidasi: ambang terbalik
    /// (`auto_accept < reject`) akan membuat setiap dokumen berstatus `Reject`, dan
    /// kesalahan seperti itu mudah terjadi saat menyapu banyak nilai di E6.
    fn thresholds(&self) -> po_core::Thresholds {
        let mut t = po_core::Thresholds::default();
        t.auto_accept = self.auto_accept.clamp(0.0, 1.0);
        t.reject = self.reject.clamp(0.0, 1.0);
        if t.reject > t.auto_accept {
            t.reject = t.auto_accept;
        }
        t
    }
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
        no_validate: cli.no_validate,
        ocr: cli.ocr.clone(),
        input: cli.input.clone(),
        auto_accept: cli.auto_accept,
        reject: cli.reject,
        out: cli.out.clone(),
    }
}

/// Ringkas `Report` menjadi `RunResult` (bentuk yang dibandingkan & disimpan).
fn summarize(report: &Report, cfg: &RunConfig) -> RunResult {
    let fields_correct: u64 = report.fields.values().map(|f| f.tp).sum();
    let fields_total: u64 = report.fields.values().map(|f| f.tp + f.fp + f.fn_).sum();
    RunResult {
        config: Some(cfg.clone()),
        documents: report.documents as usize,
        documents_exact: report.documents_exact as usize,
        skipped: report.skipped as usize,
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
        // Diisi pemanggil dari `Usage` (token & latensi baru diketahui setelah percobaan
        // selesai). Nilai nol di sini berarti "tidak dilaporkan", bukan "nol token".
        tokens_used: 0,
        mean_latency_ms: 0.0,
        mean_cer: if report.ocr_samples == 0 {
            None
        } else {
            Some(report.mean_cer())
        },
        mean_wer: if report.ocr_samples == 0 {
            None
        } else {
            Some(report.mean_wer())
        },
        ocr_source: if report.ocr_sources.is_empty() {
            None
        } else {
            let v: Vec<String> = report
                .ocr_sources
                .iter()
                .map(|(k, n)| format!("{k} ({n})"))
                .collect();
            Some(v.join(", "))
        },
        blocking_total: report.kritis_total as usize,
        blocking_leaked: report.kritis_lolos as usize,
        notes: Vec::new(),
        urgent_truth: report.urgent_truth as usize,
        urgent_detected: report.urgent_detected as usize,
        urgent_false: report.urgent_false as usize,
        normal_truth: report.normal_truth as usize,
        score_min: report.document_score_min,
        score_max: report.document_score_max,
        score_below_one: report.document_score_below_one as usize,
    }
}

fn print_summary(report: &Report) {
    println!();
    println!("mikro F1         : {:.3}", report.micro_f1());
    println!("makro F1         : {:.3}", report.macro_f1());
    println!(
        "dokumen tepat    : {:.1}%",
        report.document_success_rate() * 100.0
    );
    if report.skipped > 0 {
        println!("dokumen dilewati : {}", report.skipped);
    }
    println!(
        "presisi auto-acc : {:.1}%",
        report.auto_accept_precision() * 100.0
    );
    match report.urgent_recall() {
        Some(r) => println!(
            "prioritas (E7)   : recall {:.1}% ({}/{}) · presisi {}",
            r * 100.0,
            report.urgent_detected,
            report.urgent_truth,
            report
                .urgent_precision()
                .map(|p| format!("{:.1}%", p * 100.0))
                .unwrap_or_else(|| "—".into())
        ),
        None => println!("prioritas (E7)   : — (tidak ada dokumen mendesak)"),
    }
    if report.ocr_samples > 0 {
        println!(
            "teks masukan     : CER {:.3} · WER {:.3} ({} dokumen)",
            report.mean_cer(),
            report.mean_wer(),
            report.ocr_samples
        );
        let asal: Vec<String> = report
            .ocr_sources
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        println!("asal teks        : {}", asal.join(", "));
    }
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
    thresholds: po_core::Thresholds,
) -> Result<(Report, Vec<String>, Usage)> {
    println!("provider : {}", provider.name());
    println!("model    : {}", provider.model());
    println!("dokumen  : {} ({})", docs.len(), cli.dataset.display());
    println!("prompt   : {}", cli.prompt);
    println!("teks     : {}", cli.ocr);
    println!("masukan  : {}", cli.input);

    let mut report = Report::default();
    let mut details: Vec<String> = Vec::new();
    details.push("dokumen,kategori,field,prediksi,ground_truth,hasil,confidence".to_string());
    let mut usage = Usage::default();

    let scratch = ocr_scratch(cli);
    if scratch.exists() {
        let _ = std::fs::remove_dir_all(&scratch);
    }

    for doc in docs {
        let gt_text = std::fs::read_to_string(&doc.expected_path)
            .with_context(|| format!("gagal membaca {}", doc.expected_path.display()))?;
        let gt_raw: RawExtraction = serde_json::from_str(&gt_text).with_context(|| {
            format!(
                "ground truth bukan JSON sah: {}",
                doc.expected_path.display()
            )
        })?;
        let gt = gt_raw.normalize();

        // Teks masukan. Sumbernya dicatat per dokumen (lihat `input_for`):
        // 1. `text-layer` — PDF digital, tanpa OCR (paling akurat, bukan jasa OCR);
        // 2. `tesseract` / `tesseract-pre` — OCR berkas asli (jalur sistem, E1/E4);
        // 3. `synthetic` — teks dibangun dari ground truth (batas atas LLM saja).
        //
        // Jalur multimodal (E4): berkas asli dikirim ke model vision, tanpa OCR sama sekali.
        // CER/WER tidak diukur di sini karena tidak ada langkah OCR yang bisa dinilai —
        // mencatat CER 0 untuk jalur ini akan tampak seperti OCR sempurna.
        let mut input_text = String::new();

        let output = if cli.input == "gambar" {
            let src = source_file_of(doc);
            let bytes = match std::fs::read(&src) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!(
                        "{}: berkas sumber tidak terbaca ({}): {e}",
                        doc.id,
                        src.display()
                    );
                    report.skipped += 1;
                    continue;
                }
            };
            match po_llm::multimodal::validate_image(&bytes) {
                Ok(mime) => provider.extract_image(&bytes, mime).await,
                Err(e) => {
                    eprintln!("{}: {e}", doc.id);
                    report.skipped += 1;
                    continue;
                }
            }
        } else {
            // Asal teks dicatat per dokumen: lapisan PDF, OCR, atau sintetis.
            let o = input_for(doc, &gt, &cli.ocr, &scratch).await?;
            input_text = o.text.clone();

            // CER/WER terhadap teks acuan. Acuan = teks sintetis dari ground truth,
            // satu-satunya "transkripsi ideal" yang tersedia. Ini mengukur kesetiaan OCR,
            // bukan kesetiaan LLM: F1 tetap diukur terpisah.
            let acuan = synthesize_ocr_text(&gt);
            report.ocr_samples += 1;
            report.cer_sum += okr::cer(&acuan, &input_text);
            report.wer_sum += okr::wer(&acuan, &input_text);
            *report.ocr_sources.entry(o.asal.to_string()).or_insert(0) += 1;
            if let Some(deg) = o.skew_deg {
                report.skew_sum += deg.abs();
                report.skew_n += 1;
            }
            if cli.fixture {
                // Mode fixture: provider mock membaca ground truth lalu merusaknya. Dipakai
                // untuk menguji jalur evaluasi & kalibrasi tanpa biaya API.
                let p = MockProvider::with_fixture_doc(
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
            }
        };

        let mut tokens_used: i64 = 0;
        let mut latency_ms: i64 = 0;

        // Prioritas: label dari JSON LLM digabung dengan label yang terbaca di teks
        // masukan. `label_llm` disimpan terpisah karena setelah normalisasi hanya tersisa
        // satu nilai — konflik antara keduanya hilang.
        let mut label_llm: Option<po_core::Priority> = None;
        let predicted = match output {
            Ok(o) => {
                tokens_used += o.tokens_used.unwrap_or(0);
                latency_ms += o.latency_ms.max(0);
                match po_core::schema::parse_llm_json(&o.raw) {
                    Ok(raw) => {
                        label_llm = raw.priority.as_deref().and_then(po_core::Priority::parse);
                        raw.normalize()
                    }
                    Err(e) => {
                        details.push(format!(
                            "{},{},<parse>,gagal,OK,parse_error,",
                            doc.id, doc.category
                        ));
                        eprintln!("{}: JSON tidak valid ({e})", doc.id);
                        RawExtraction::default().normalize()
                    }
                }
            }
            Err(e) => {
                eprintln!("{}: provider gagal ({e})", doc.id);
                RawExtraction::default().normalize()
            }
        };

        // ---- Validasi (E5) ----
        //
        // Validasi **selalu** dijalankan penuh: temuan yang *seharusnya* muncul adalah data
        // E5, bukan sesuatu yang boleh dihilangkan. Yang diubah oleh `--no-validate` adalah
        // apakah temuan itu **dipakai** untuk mengambil keputusan — persis seperti sistem
        // yang tidak punya tahap validasi.
        //
        // Rancangan ini lebih jujur daripada "mematikan validasi lalu mengukur F1": F1 tidak
        // berubah ketika validasi dimatikan (validasi tidak memperbaiki nilai hasil ekstraksi),
        // sehingga hanya menghitung F1 akan menyimpulkan "validasi tidak berpengaruh" untuk
        // alasan yang salah. Yang diukur `docs/06` adalah berapa kesalahan aritmatika yang
        // **lolos ke penyimpanan**.
        let findings_penuh = validate(&predicted, &ValidationContext::new(*today));
        let kritis_penuh = findings_penuh
            .iter()
            .filter(|f| f.severity == po_core::Severity::Critical)
            .count();
        report.kritis_total += kritis_penuh as u64;
        if kritis_penuh > 0 {
            report.dokumen_dengan_kritis += 1;
        }

        let findings: Vec<po_core::Finding> = if cli.cli_validate() {
            findings_penuh
        } else {
            // Kondisi kontrol: tidak ada temuan yang dipakai, sehingga keputusan hanya
            // ditentukan skor keyakinan.
            Vec::new()
        };

        // Berapa temuan kritis yang **lolos** ke antrean simpan?
        //
        // - Validasi aktif: tidak ada. Temuan kritis memaksa keputusan `Reject`, dan
        //   `is_blocking` dihitung dari `kritis > 0`.
        // - Validasi dimatikan: seluruh temuan kritis lolos — persis yang diukur E5.
        //
        // Dihitung setelah `summary` agar angkanya berasal dari objek yang sama dengan
        // keputusan, bukan dari variabel terpisah yang bisa menyimpang.

        let summary = ValidationSummary::from_findings(&findings);
        if !summary.is_blocking() {
            report.kritis_lolos += kritis_penuh as u64;
            if kritis_penuh > 0 {
                report.dokumen_kritis_lolos += 1;
            }
        }

        let field_scores =
            po_core::confidence::score_document_fields(&predicted, &findings, None, thresholds);
        let overall = po_core::confidence::document_score(
            &field_scores
                .iter()
                .map(|(p, s)| (p.as_str(), s.clone()))
                .collect::<Vec<_>>(),
        );
        report.note_document_score(overall);

        let decision = if summary.is_blocking() {
            Decision::Reject
        } else if overall >= thresholds.auto_accept {
            Decision::AutoAccept
        } else if overall < thresholds.reject {
            Decision::Reject
        } else {
            Decision::Review
        };
        *report
            .decisions
            .entry(decision.label().to_string())
            .or_insert(0) += 1;

        // ---- Prioritas mendesak (E7) ----
        //
        // Keputusan memakai **dua** sumber: label JSON dari model dan label yang benar-benar
        // tercetak di teks masukan (`po_core::priority::decide`). Diukur sebagai klasifikasi
        // biner per dokumen, bukan sebagai field F1: "mendesak" adalah sifat dokumen yang
        // punya akibat operasional (urutan antrean), dan presisi/recall lebih mudah
        // ditafsirkan daripada F1 sebuah field teks.
        let keputusan_prioritas = po_core::priority::decide(label_llm, &input_text);
        let sebenarnya = gt.priority;
        match (sebenarnya, keputusan_prioritas.priority()) {
            (po_core::Priority::Urgent, po_core::Priority::Urgent) => report.urgent_detected += 1,
            (po_core::Priority::Urgent, po_core::Priority::Normal) => {}
            (po_core::Priority::Normal, po_core::Priority::Urgent) => report.urgent_false += 1,
            (po_core::Priority::Normal, po_core::Priority::Normal) => {}
        }
        if sebenarnya == po_core::Priority::Urgent {
            report.urgent_truth += 1;
        } else {
            report.normal_truth += 1;
        }
        if keputusan_prioritas.is_conflict() {
            report.priority_conflict += 1;
        } else if label_llm.is_some() {
            report.priority_agree += 1;
        }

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

        usage.tokens += tokens_used;
        usage.latency_ms += latency_ms;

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
            if doc_all_correct {
                "tepat"
            } else {
                "ada selisih"
            }
        );
    }

    Ok((report, details, usage))
}

// ---------------------------------------------------------------------------
// Dataset
// ---------------------------------------------------------------------------

/// Pemakaian sumber daya selama satu percobaan — bahan analisis E3 (biaya & latensi).
#[derive(Debug, Clone, Copy, Default)]
struct Usage {
    tokens: i64,
    latency_ms: i64,
}

/// Harga indikatif untuk memperkirakan biaya (USD per 1 juta token).
///
/// Angka ini **bukan** tagihan resmi dan bisa berubah kapan saja; fungsinya hanya memberi
/// urutan besaran saat memilih model untuk eksperimen. Nilai yang dipakai di skripsi harus
/// diambil dari halaman harga resmi penyedia dan dicatat tanggalnya.
pub struct PricePerMillion {
    pub input: f64,
    pub output: f64,
}

impl PricePerMillion {
    /// Perkiraan kasar untuk model kelas `gpt-4o-mini`. Input diasumsikan 3/4 dari token.
    pub const GPT_4O_MINI: PricePerMillion = PricePerMillion {
        input: 0.15,
        output: 0.60,
    };
    /// Perkiraan kasar untuk model kelas `gpt-4o`.
    pub const GPT_4O: PricePerMillion = PricePerMillion {
        input: 2.50,
        output: 10.00,
    };
}

impl Usage {
    /// Biaya perkiraan dalam USD. `None` bila provider tidak melaporkan token.
    pub fn cost_usd(&self, price: PricePerMillion) -> Option<f64> {
        if self.tokens == 0 {
            return None;
        }
        let input = self.tokens as f64 * 0.75;
        let output = self.tokens as f64 * 0.25;
        Some((input * price.input + output * price.output) / 1_000_000.0)
    }

    pub fn mean_latency_ms(&self, documents: usize) -> f64 {
        if documents == 0 {
            0.0
        } else {
            self.latency_ms as f64 / documents as f64
        }
    }
}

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

/// Folder kerja untuk raster & preprocessing. Dibersihkan di awal setiap percobaan supaya
/// halaman dari dokumen sebelumnya tidak terbaca sebagai halaman dokumen berikutnya.
fn ocr_scratch(cli: &Cli) -> PathBuf {
    let dir = cli.out.join(".ocr-work");
    dir
}

/// Periksa nilai `--texts` sebelum percobaan dimulai.
fn cek_mode_teks(mode: &str) -> Result<()> {
    const TEXTS: [&str; 4] = ["auto", "synthetic", "tesseract", "tesseract-pre"];
    if TEXTS.contains(&mode) {
        Ok(())
    } else {
        anyhow::bail!(
            "--texts '{mode}' tidak dikenal (pilihan: {})",
            TEXTS.join(" | ")
        )
    }
}

/// Pilih teks masukan sesuai `--ocr` (E1/E4).
///
/// Tiga sumber teks berbeda jawaban metodologis:
/// - `synthetic` — teks sintetis dari ground truth: mengukur **LLM saja** (batas atas);
/// - `auto` — `source.txt` bila dataset menyediakannya (rekaman OCR sungguhan), jika tidak
///   jatuh ke teks sintetis;
/// - `tesseract` — teks PDF digital (`pdftotext`) atau OCR Tesseract pada raster halaman;
/// - `tesseract-pre` — sama, tetapi raster di-*preprocess* (grayscale + ambang) lebih dulu:
///   pasangan pembanding E1 (mentah vs preprocessing).
///
/// Mengaburkan sumber-sumber ini adalah kesalahan metodologi yang paling sering muncul pada
/// skripsi bertopik OCR+LLM: F1 tinggi dari teks sintetis mudah disalahartikan sebagai
/// keberhasilan sistem.
async fn input_text_for(
    doc: &Doc,
    gt: &NormalizedPo,
    mode: &str,
    scratch: &Path,
) -> Result<String> {
    Ok(input_for(doc, gt, mode, scratch).await?.text)
}

/// Seperti [`input_text_for`], tetapi mengembalikan asal-usul teks (asal ini dilaporkan di
/// laporan: angka CER tanpa keterangan sumber tidak bisa dibandingkan).
/// `async` karena jalur `tesseract`/`tesseract-pre` memanggil `okr::text_from_file`, yang
/// menjalankan Poppler/Tesseract lewat proses asinkron.
async fn input_for(
    doc: &Doc,
    gt: &NormalizedPo,
    mode: &str,
    scratch: &Path,
) -> Result<okr::OcrOutcome> {
    match mode {
        "synthetic" => Ok(okr::OcrOutcome {
            text: synthesize_ocr_text(gt),
            asal: "synthetic",
            skew_deg: None,
        }),
        "auto" => match std::fs::read_to_string(doc.source_text_path()) {
            Ok(t) if t.trim().chars().count() >= 20 => Ok(okr::OcrOutcome {
                text: t,
                asal: "source.txt",
                skew_deg: None,
            }),
            _ => Ok(okr::OcrOutcome {
                text: synthesize_ocr_text(gt),
                asal: "synthetic",
                skew_deg: None,
            }),
        },
        "tesseract" | "tesseract-pre" => {
            let pre = mode.ends_with("-pre");
            // `.with_context` hanya ada pada `Result`; fungsi ini mengembalikan future,
            // jadi harus di-`await` lebih dulu.
            okr::text_from_file(&source_file_of(doc), scratch, pre)
                .await
                .with_context(|| format!("{}: OCR berkas asli gagal", doc.id))
        }
        other => {
            anyhow::bail!("--ocr '{other}' tidak dikenal (auto|synthetic|tesseract|tesseract-pre)")
        }
    }
}

/// Berkas asli dokumen: `source.pdf` bila ada, selain itu gambar pertama yang ditemukan.
fn source_file_of(doc: &Doc) -> PathBuf {
    let pdf = doc.dir.join("source.pdf");
    if pdf.exists() {
        return pdf;
    }
    for ext in ["png", "jpg", "jpeg"] {
        let p = doc.dir.join(format!("source.{ext}"));
        if p.exists() {
            return p;
        }
    }
    pdf // tidak ada; pemanggil akan mendapat galat yang menyebut jalurnya
}

/// Buat "teks OCR" dari ground truth, untuk dokumen yang tidak punya `source.txt`.
///
/// Tujuannya bukan meniru Tesseract, melainkan memberi masukan yang formatnya menyerupai
/// teks PO sehingga baseline heuristik punya peluang adil. Keluaran Tesseract yang asli
/// bisa direkam ke `source.txt` saat menjalankan OCR sungguhan (`po-app extract --dump-text`).
fn synthesize_ocr_text(po: &NormalizedPo) -> String {
    let mut s = String::from("PURCHASE ORDER\n");
    // Label prioritas ikut ditulis bila dokumennya mendesak. Tanpa ini, teks masukan
    // kehilangan satu-satunya bukti yang dipakai untuk keputusan prioritas, dan presisi
    // E7 akan terukur dari informasi yang memang tidak pernah diberikan kepadanya.
    // Dokumen normal tidak perlu baris ini: ketiadaan penanda sudah berarti normal.
    if po.priority.is_urgent() {
        s.push_str(&format!("Prioritas : {}\n", "SEGERA (mendesak)"));
    }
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
    // Ongkir & diskon hanya ditulis bila dokumennya memang punya. Dulu keduanya tidak
    // pernah ditulis di sini, padahal 10 dokumen punya `shipping` dan 7 punya `discount`:
    // teks yang menjadi masukan baseline kehilangan informasi yang ada di ground truth,
    // lalu F1 dua field itu tampak 0,000 seolah sistem gagal. Kegagalannya ada di
    // pembangkit teks, bukan di ekstraktor — dan itu jenis kesalahan yang paling mahal
    // karena angkanya terlihat sah.
    if po.shipping_or_zero().as_i64() != 0 {
        s.push_str(&format!(
            "Ongkos Kirim {}\n",
            po_core::money::format_thousands(po.shipping_or_zero().as_i64())
        ));
    }
    if po.discount_or_zero().as_i64() != 0 {
        s.push_str(&format!(
            "Diskon {}\n",
            po_core::money::format_thousands(po.discount_or_zero().as_i64())
        ));
    }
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
        Value::text(pred.supplier.as_ref().and_then(|s| s.npwp.as_deref())),
        Value::text(truth.supplier.as_ref().and_then(|s| s.npwp.as_deref())),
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
    // `number_opsional`: nol = "tidak disebut", bukan nilai. Dokumen yang tidak memuat
    // baris ongkir menyimpan 0 di ground truth; membandingkannya sebagai angka membuat
    // dua sisi yang sama-sama kosong tercatat FalseNegative.
    push(
        "shipping",
        Value::number_opsional(pred.shipping.map(|v| v.as_i64())),
        Value::number_opsional(truth.shipping.map(|v| v.as_i64())),
    );
    push(
        "discount",
        Value::number_opsional(pred.discount.map(|v| v.as_i64())),
        Value::number_opsional(truth.discount.map(|v| v.as_i64())),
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
    if report.skipped > 0 {
        s.push_str(&format!(
            "- Dokumen dilewati: {} (berkas tidak terbaca / provider menolak)\n",
            report.skipped
        ));
    }
    s.push_str(&format!("- Toleransi nominal: Rp {:.0}\n", cli.tolerance));
    s.push_str(&format!("- Tanggal acuan V2: {}\n", cli.today));
    s.push_str(&format!(
        "- Validasi V1–V8: {}\n\n",
        if cli.cli_validate() {
            "**aktif**"
        } else {
            "**dimatikan (kondisi kontrol E5)**"
        }
    ));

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
        "| Presisi auto-accept | {:.1}% ({}/{} dokumen) |\n",
        report.auto_accept_precision() * 100.0,
        report.auto_accept_total - report.auto_accept_but_wrong,
        report.auto_accept_total
    ));
    // Rentang skor: tanpa ini, "presisi 100%" mudah dibaca sebagai "sistem yakin
    // sempurna". Yang sebenarnya terjadi bisa saja semua dokumen berada di 0,87 —
    // hanya sedikit di atas ambang 0,85 — dan itu kesimpulan yang berbeda.
    if let (Some(min), Some(max)) = (report.document_score_min, report.document_score_max) {
        s.push_str(&format!(
            "| Skor dokumen (min – maks) | {min:.3} – {max:.3} |\n",
        ));
        s.push_str(&format!(
            "| Dokumen dengan skor < 1,0 | {} dari {} |\n",
            report.document_score_below_one, report.documents
        ));
    }
    s.push('\n');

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

    // Kualitas teks masukan (E1). Hanya ditampilkan bila ada sampel, supaya laporan tidak
    // memuat baris "CER 0.000" yang mudah disalahartikan sebagai OCR sempurna.
    if report.ocr_samples > 0 {
        s.push_str("\n## Kualitas Teks Masukan (E1)\n\n");
        s.push_str("| Metrik | Nilai |\n|---|---|\n");
        s.push_str(&format!("| CER rata-rata | {:.3} |\n", report.mean_cer()));
        s.push_str(&format!("| WER rata-rata | {:.3} |\n", report.mean_wer()));
        if let Some(skew) = report.mean_skew() {
            s.push_str(&format!("| Koreksi kemiringan rata-rata | {skew:.2}° |\n",));
        }
        s.push_str(&format!("| Sampel | {} dokumen |\n", report.ocr_samples));
        s.push_str("\nAsal teks masukan:\n\n");
        for (asal, n) in &report.ocr_sources {
            s.push_str(&format!("- `{asal}`: {n} dokumen\n"));
        }
        s.push_str(
            "\nCER/WER dihitung terhadap teks sintetis dari ground truth. Teks itu adalah\n\
             satu-satunya transkripsi ideal yang tersedia, sehingga angka ini mengukur\n\
             **kesetiaan OCR**, bukan kesetiaan LLM. Untuk `asal = text-layer` nilainya\n\
             mendekati 0 karena PDF digital memang tidak perlu OCR — jangan dilaporkan\n\
             sebagai bukti kualitas Tesseract.\n",
        );
    }

    // Khasiat validasi (E5). Ditampilkan selalu: angka "0 dari N" adalah temuan yang sah
    // dan justru paling sering ditanyakan penguji.
    s.push_str("\n## Khasiat Validasi (E5)\n\n");
    s.push_str("| Metrik | Nilai |\n|---|---|\n");
    s.push_str(&format!(
        "| Temuan kritis (validasi penuh) | {} pada {} dokumen |\n",
        report.kritis_total, report.dokumen_dengan_kritis
    ));
    s.push_str(&format!(
        "| Temuan kritis yang lolos | {} pada {} dokumen |\n",
        report.kritis_lolos, report.dokumen_kritis_lolos
    ));
    match report.blocking_rate() {
        Some(r) => s.push_str(&format!(
            "| Temuan kritis tertahan | {:.1}% |\n\n",
            r * 100.0
        )),
        None => s.push_str(
            "| Temuan kritis tertahan | — (tidak ada temuan kritis pada percobaan ini) |\n\n",
        ),
    }
    s.push_str("\n## Distribusi Keputusan Sistem\n\n");
    s.push_str("| Keputusan | Jumlah |\n|---|---|\n");
    for (k, v) in &report.decisions {
        s.push_str(&format!("| {k} | {v} |\n"));
    }

    // Prioritas mendesak (E7). Ditampilkan selalu — termasuk saat tidak ada dokumen
    // mendesak — karena "recall —" adalah informasi yang sah, sedangkan menghilangkan
    // bagian ini membuat pembaca mengira prioritas tidak diukur sama sekali.
    s.push_str("\n## Deteksi Prioritas Mendesak (E7)\n\n");
    s.push_str("| Metrik | Nilai |\n|---|---|\n");
    match report.urgent_recall() {
        Some(r) => s.push_str(&format!(
            "| Recall dokumen mendesak | {:.1}% ({}/{}) |\n",
            r * 100.0,
            report.urgent_detected,
            report.urgent_truth
        )),
        None => {
            s.push_str("| Recall dokumen mendesak | — (tidak ada dokumen mendesak di dataset) |\n")
        }
    }
    match report.urgent_precision() {
        Some(p) => s.push_str(&format!("| Presisi | {:.1}% |\n", p * 100.0)),
        None => s.push_str("| Presisi | — (sistem tidak menyebut satu pun dokumen mendesak) |\n"),
    }
    match report.urgent_accuracy() {
        Some(a) => s.push_str(&format!("| Akurasi biner | {:.1}% |\n", a * 100.0)),
        None => s.push_str("| Akurasi biner | — |\n"),
    }
    s.push_str(&format!(
        "| Dokumen normal (ground truth) | {} |\n",
        report.normal_truth
    ));
    s.push_str(&format!(
        "| Salah sebut mendesak (alarm palsu) | {} |\n",
        report.urgent_false
    ));
    s.push_str(&format!(
        "| Label LLM sepakat dengan dokumen | {} dokumen |\n",
        report.priority_agree
    ));
    s.push_str(&format!(
        "| Konflik LLM vs dokumen | {} dokumen |\n",
        report.priority_conflict
    ));
    s.push_str(
        "\nKeputusan prioritas memakai **dua** sumber: label `priority` dari JSON model dan\n\
         label yang benar-benar tercetak di teks masukan (banner SEGERA / baris Prioritas).\n\
         Dokumen yang tidak memuat penanda dianggap normal, dan sistem **tidak** menyimpulkan\n\
         prioritas dari besarnya nominal atau dekatnya tanggal pengiriman. Karena dataset\n\
         sintetis menuliskan label itu ke berkas, angka di atas adalah batas atas: pada\n\
         dokumen nyata, label bisa hilang karena OCR — dan itulah yang diukur E1.\n",
    );

    s.push_str("\n## Catatan Metodologi\n\n");
    if report.kritis_lolos > 0 {
        s.push_str(
            "> **Perhatian (E5):** percobaan ini berjalan **tanpa validasi**, sehingga \
             temuan kritis tidak menahan apa pun. Angka presisi auto-accept di atas karena itu \
             **tidak boleh** dipakai sebagai gambaran sistem produksi — inilah kondisi \
             kontrol untuk E5, bukan konfigurasi yang dianjurkan.\n\n",
        );
    }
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
    use clap::Parser as _;

    /// Jalankan future di runtime kecil. Helper ini ada karena beberapa fungsi produksi
    /// (jalur OCR) kini `async`; memanggilnya tanpa runtime adalah galat kompilasi, bukan
    /// test yang lambat.
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime uji")
            .block_on(f)
    }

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
    fn teks_sintetis_memuat_label_prioritas_hanya_bila_mendesak() {
        // Regresi E7: teks sintetis dulu tidak pernah menulis prioritas, sehingga
        // keputusan prioritas hanya bisa berasal dari label JSON model.
        let normal = synthesize_ocr_text(&po_minimal());
        assert!(!normal.contains("Prioritas"));

        let mut po = po_minimal();
        po.priority = po_core::Priority::Urgent;
        let teks = synthesize_ocr_text(&po);
        assert!(teks.contains("Prioritas"));
        assert!(teks.to_uppercase().contains("SEGERA"));

        // Dan label itu harus benar-benar terbaca oleh modul deteksi.
        assert_eq!(
            po_core::read_priority(&teks).priority,
            po_core::Priority::Urgent
        );
    }

    #[test]
    fn teks_sintetis_memuat_ongkir_dan_diskon_bila_ada() {
        // Regresi E0: teks sintetis tidak pernah menulis "Ongkos Kirim"/"Diskon",
        // padahal 16 dari 54 dokumen memilikinya (10 ongkir, 7 diskon, 1 keduanya).
        // Baseline lalu tidak punya cara menemukan nilai itu, dan F1 dua field tampak
        // 0,000 — terbaca sebagai kegagalan ekstraksi padahal kegagalan pembangkit teks.
        let mut po = po_minimal();
        po.shipping = Some(po_core::Rupiah(167_000));
        po.discount = Some(po_core::Rupiah(100_000));
        let t = synthesize_ocr_text(&po);
        assert!(
            t.contains("Ongkos Kirim"),
            "teks harus memuat label ongkir:\n{t}"
        );
        assert!(t.contains("167.000"), "nominal ongkir harus tertulis:\n{t}");
        assert!(t.contains("Diskon"), "teks harus memuat label diskon:\n{t}");
        assert!(t.contains("100.000"), "nominal diskon harus tertulis:\n{t}");

        // Dokumen yang tidak punya ongkir/diskon tidak boleh mendapat baris kosong
        // "Ongkos Kirim 0" — itu akan mengajari model bahwa nol adalah nilai.
        let bersih = synthesize_ocr_text(&po_minimal());
        assert!(
            !bersih.contains("Ongkos Kirim"),
            "jangan menulis nol:\n{bersih}"
        );
        assert!(!bersih.contains("Diskon"), "jangan menulis nol:\n{bersih}");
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
    fn keputusan_eval_memakai_aturan_yang_sama_dengan_pipeline() {
        // Kasus yang dulu salah: PO punya `total_amount` tetapi juga temuan kritis
        // (subtotal + PPN ≠ total). Aturan lama di eval: "ada total → AutoAccept".
        // Aturan sistem: temuan kritis → Reject. Test ini mengunci kesamaan keduanya.
        use po_core::confidence::Decision;
        use po_core::validate::{validate, ValidationContext};

        // Subtotal + pajak = 1.110.000, jadi total 5.000.000 melanggar V7 (kritis).
        let mut po = po_minimal();
        po.total_amount = Some(po_core::Rupiah(5_000_000)); // sengaja tidak konsisten
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let findings = validate(&po, &ValidationContext::new(today));
        let summary = po_core::validate::ValidationSummary::from_findings(&findings);
        let thresholds = po_core::Thresholds::default();
        let scores = po_core::confidence::score_document_fields(&po, &findings, None, thresholds);
        let overall = po_core::confidence::document_score(
            &scores
                .iter()
                .map(|(p, s)| (p.as_str(), s.clone()))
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

        assert!(
            summary.is_blocking(),
            "total yang tidak konsisten harus menghasilkan temuan kritis"
        );
        assert_eq!(
            decision,
            Decision::Reject,
            "temuan kritis harus menang atas nilai total yang ada"
        );
    }

    #[test]
    fn ambang_terbalik_dinormalkan_bukan_membuat_semua_ditolak() {
        let mut cli = Cli::parse_from(["eval", "--auto-accept", "0.5", "--reject", "0.9"]);
        let t = cli.thresholds();
        assert!(
            t.reject <= t.auto_accept,
            "reject tidak boleh melebihi auto_accept"
        );
        cli.reject = 0.4;
        cli.auto_accept = 0.6;
        let t2 = cli.thresholds();
        assert_eq!(t2.auto_accept, 0.6);
        assert_eq!(t2.reject, 0.4);
    }

    #[test]
    fn mode_ocr_synthetic_memakai_teks_buatan() {
        let gt = po_minimal();
        let doc = Doc {
            id: "PO-0001".into(),
            category: "digital".into(),
            dir: PathBuf::from("/tidak/ada"),
            expected_path: PathBuf::from("/tidak/ada/expected.json"),
        };
        let scratch = PathBuf::from("/tmp/eval-test-okr");
        let t = block_on(input_text_for(&doc, &gt, "synthetic", &scratch)).unwrap();
        assert!(t.contains("PURCHASE ORDER"), "harus teks sintetis");
        // Mode tak dikenal harus gagal jelas, bukan diam-diam memakai sintetis.
        assert!(block_on(input_text_for(&doc, &gt, "entah", &scratch)).is_err());
        // `tesseract` tanpa berkas sumber harus gagal dengan pesan, bukan teks karangan.
        assert!(block_on(input_text_for(&doc, &gt, "tesseract", &scratch)).is_err());
    }

    #[test]
    fn temuan_kritis_tidak_lolos_saat_validasi_aktif() {
        // E5 hanya bermakna bila kedua sisi diukur. Test ini menjaga arti "lolos":
        // dengan validasi aktif, ringkasan yang memblokir tidak boleh menambah hitungan.
        use po_core::validate::{validate, ValidationContext};

        let mut po = po_minimal();
        po.total_amount = Some(po_core::Rupiah(5_000_000));
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let findings = validate(&po, &ValidationContext::new(today));
        let kritis = findings
            .iter()
            .filter(|f| f.severity == po_core::Severity::Critical)
            .count();
        assert!(kritis > 0);

        let aktif = ValidationSummary::from_findings(&findings);
        assert!(aktif.is_blocking(), "temuan kritis harus memblokir");
        // Tanpa temuan (kondisi kontrol), tidak ada yang memblokir → semua lolos.
        let mati = ValidationSummary::from_findings(&[]);
        assert!(!mati.is_blocking());
    }

    #[test]
    fn mode_teks_tak_dikenal_ditolak_di_awal() {
        // Salah eja seperti `--texts tesseract-pre,` (koma di akhir menghasilkan entri
        // kosong) sebelumnya hanya terlihat sebagai "semua dokumen dilewati" — gejalanya
        // sama dengan Tesseract yang tidak terpasang, padahal penyebabnya lain.
        assert!(cek_mode_teks("synthetic").is_ok());
        assert!(cek_mode_teks("tesseract-pre").is_ok());
        for salah in ["", "Synthetic", "ocr", "tesseract_pre"] {
            let e = cek_mode_teks(salah).unwrap_err().to_string();
            assert!(e.contains("--texts"), "pesan harus menyebut opsi: {e}");
            assert!(
                e.contains("tesseract-pre"),
                "pesan harus menyebut pilihan: {e}"
            );
        }
    }

    #[test]
    fn biaya_dan_latensi_dihitung_dari_token() {
        let u = Usage {
            tokens: 1_000_000,
            latency_ms: 2_000,
        };
        let biaya = u.cost_usd(PricePerMillion::GPT_4O_MINI).unwrap();
        // 750k token input * 0.15 + 250k * 0.60 = 0.1125 + 0.15 = 0.2625
        assert!((biaya - 0.2625).abs() < 1e-6, "dapat {biaya}");
        assert_eq!(u.mean_latency_ms(0), 0.0);
        assert_eq!(u.mean_latency_ms(2), 1000.0);
        // Tanpa laporan token, biaya tidak boleh dikarang.
        assert!(Usage::default().cost_usd(PricePerMillion::GPT_4O).is_none());
    }

    fn kalibrasi(skor: f64, nilai_tepat: bool, ditolak_validasi: bool) -> DokumenKalibrasi {
        DokumenKalibrasi {
            skor,
            nilai_tepat,
            ditolak_validasi,
            dirusak: false,
        }
    }

    #[test]
    fn ambang_otomatis_tidak_menghitung_dokumen_yang_ditolak_validasi() {
        // E6 sempat melaporkan "ambang 0.70 → 54/54 auto-accept, presisi 59.3%",
        // padahal E0 pada dokumen yang sama mencatat 28/28 auto-accept benar.
        // Sebabnya: sapuan ambang hanya memeriksa skor, sedangkan pipeline menolak
        // dokumen bertemuan kritis sebelum auto-accept.
        let data = [
            kalibrasi(0.99, true, false),
            kalibrasi(0.98, true, false),
            kalibrasi(0.97, false, true),
        ];
        let titik = sapu_ambang(&data, 0.95);
        assert_eq!(
            titik.auto_accept, 2,
            "yang ditolak validasi tidak ikut dihitung"
        );
        assert_eq!(titik.ditolak, 1);
        assert!(
            (titik.presisi() - 1.0).abs() < 1e-9,
            "dapat {}",
            titik.presisi()
        );
    }

    #[test]
    fn ambang_terbaik_memilih_presisi_lalu_jumlah_auto_accept() {
        // 0.70 menerima 3 dokumen (1 salah), 0.90 menerima 2 (keduanya benar).
        // Presisi didahulukan, jadi 0.90 menang walau menerima lebih sedikit.
        let data = [
            kalibrasi(0.95, true, false),
            kalibrasi(0.92, true, false),
            kalibrasi(0.72, false, false),
        ];
        let titik = ambang_terbaik(&data, &[0.70, 0.90]).unwrap();
        assert!(
            (titik.ambang - 0.90).abs() < 1e-9,
            "dapat ambang {}",
            titik.ambang
        );
        assert_eq!(titik.auto_accept, 2);

        // Ambang tanpa satu pun auto-accept bukan titik operasi: kalau semua kandidat
        // kosong, hasilnya None — bukan "presisi 0%".
        assert!(ambang_terbaik(&data, &[0.99]).is_none());
    }

    #[test]
    fn ringkasan_ambang_memakai_aturan_yang_sama_dengan_tabel() {
        // Nilai yang dilaporkan `bab5-ringkas` harus dapat dicari ulang di tabelnya.
        let data = [
            kalibrasi(0.99, true, false),
            kalibrasi(0.86, true, false),
            kalibrasi(0.71, false, false),
        ];
        let kandidat = [0.70, 0.85, 0.95];
        let titik = ambang_terbaik(&data, &kandidat).unwrap();
        let dari_tabel = kandidat
            .iter()
            .map(|&t| sapu_ambang(&data, t))
            .find(|x| (x.ambang - titik.ambang).abs() < 1e-9)
            .expect("ambang terbaik harus ada di tabel");
        assert_eq!(dari_tabel.auto_accept, titik.auto_accept);
        assert!((dari_tabel.presisi() - titik.presisi()).abs() < 1e-12);
    }

    #[test]
    fn ambang_di_bawah_skor_terendah_ditandai_tidak_berpengaruh() {
        // Kasus nyata E0 dataset 200: semua dokumen berskor 0,866–0,870, sedangkan
        // ambang yang disapu 0,70–0,95. Empat baris pertama tabelnya identik — dan itu
        // bukan bukti kalibrasi bagus, melainkan bukti ambang itu tidak membelah data.
        let data = [
            kalibrasi(0.870, true, false),
            kalibrasi(0.868, true, false),
            kalibrasi(0.866, true, false),
        ];
        let dp = daya_pisah(&data).expect("ada skor");
        assert!((dp.lebar() - 0.004).abs() < 1e-9);
        // 0,865 juga ikut: skor terendah adalah 0,866, jadi ambang 0,865 masih di
        // bawahnya. Hanya ambang 0,90 yang benar-benar membelah data.
        assert_eq!(
            dp.ambang_tak_berpengaruh(&[0.70, 0.85, 0.865, 0.90]),
            vec![0.70, 0.85, 0.865]
        );

        // Kalau skornya benar-benar menyebar, tidak ada yang perlu diperingatkan.
        // Kandidat dimulai dari 0,75 — di atas skor terendah 0,71 — karena ambang 0,70
        // memang tetap "di bawah skor terendah" walau datanya menyebar.
        let sebar = [kalibrasi(0.99, true, false), kalibrasi(0.71, false, false)];
        let dp = daya_pisah(&sebar).expect("ada skor");
        assert!(dp.ambang_tak_berpengaruh(&[0.75, 0.85, 0.95]).is_empty());
    }

    #[test]
    fn peringatan_daya_pisah_membedakan_data_bersih_dari_perusakan_yang_tidak_sampai() {
        // Kasus E6 asli: 200 dokumen di 0,866–0,870. Peringatan harus muncul, menyebut
        // jumlah nilai berbeda, dan menyarankan `--fixture` karena data belum dirusak.
        let rapat: Vec<DokumenKalibrasi> = (0..200)
            .map(|i| kalibrasi(0.866 + (i % 5) as f64 * 0.001, true, false))
            .collect();
        let kandidat = [0.70, 0.85, 0.90];
        let p = peringatan_daya_pisah(&rapat, &kandidat, false).expect("harus diperingatkan");
        assert!(p.contains("5 nilai berbeda"), "dapat: {p}");
        assert!(
            p.contains("--fixture"),
            "data bersih disarankan lewat fixture"
        );
        assert!(
            !p.contains("sudah** memakai `--fixture`"),
            "jangan menyalahkan fixture bila tidak dipakai"
        );

        // Bila `--fixture` sudah dipakai tetapi skor tetap rapat, penyebabnya bukan data.
        // Pesan harus berubah, supaya pembaca tidak disuruh menambahkan fixture lagi.
        let p = peringatan_daya_pisah(&rapat, &kandidat, true).expect("tetap diperingatkan");
        assert!(p.contains("sudah** memakai `--fixture`"), "dapat: {p}");

        // Skor yang benar-benar menyebar tidak memicu peringatan sama sekali.
        let sebar: Vec<DokumenKalibrasi> = (0..10)
            .map(|i| kalibrasi(0.60 + i as f64 * 0.04, true, false))
            .collect();
        assert!(peringatan_daya_pisah(&sebar, &[0.70, 0.85], false).is_none());
    }

    #[test]
    fn data_menyebar_diberi_catatan_yang_berbeda_dari_data_bertumpuk() {
        // Kasus E6b: skor 0,737–0,870 (lebar 0,133), ambang tertinggi 0,95 tidak menerima
        // apa pun. Kalimat "barisnya identik karena ambang tidak membelah data" akan salah
        // di sini — tabelnya jelas berbeda di setiap ambang yang membelah.
        let sebar: Vec<DokumenKalibrasi> = (0..20)
            .map(|i| kalibrasi(0.737 + i as f64 * 0.007, i % 3 != 0, false))
            .collect();
        let p = peringatan_daya_pisah(&sebar, &[0.70, 0.85, 0.95], true)
            .expect("ambang tertinggi kosong harus dicatat");
        assert!(p.contains("Ambang tertinggi"), "dapat: {p}");
        // Kalimat khusus data bertumpuk tidak boleh muncul: di sini setiap ambang yang
        // membelah data memang menghasilkan baris berbeda.
        assert!(!p.contains("tidak pernah membelah data"), "dapat: {p}");
        assert!(!p.contains("sudah** memakai `--fixture`"), "dapat: {p}");

        // Ambang di bawah skor terendah pada data menyebar disebutkan sebagai wajar,
        // bukan sebagai tanda kalibrasi gagal.
        let p = peringatan_daya_pisah(&sebar, &[0.60, 0.85], true).expect("0,60 di bawah 0,737");
        assert!(p.contains("bukan tanda kalibrasi gagal"), "dapat: {p}");
    }

    #[test]
    fn jumlah_skor_unik_mengabaikan_beda_di_bawah_tiga_desimal() {
        // Laporan menampilkan tiga desimal; dua skor yang hanya berbeda di desimal
        // keempat tidak boleh dihitung sebagai dua titik data.
        let data = [
            kalibrasi(0.8661, true, false),
            kalibrasi(0.8664, true, false),
            kalibrasi(0.870, true, false),
        ];
        assert_eq!(jumlah_skor_unik(&data), 2);
    }

    #[test]
    fn sel_csv_mengutip_label_yang_memuat_koma() {
        // Label percobaan berbentuk "baseline provider=mock, prompt=v2, masukan=auto".
        // Tanpa kutip ganda, satu baris comparison.csv akan bergeser tiga kolom dan
        // grafik perbandingan membaca angka dari kolom yang salah.
        let sel = csv_cell("baseline provider=mock, prompt=v2");
        assert!(
            sel.starts_with('"') && sel.ends_with('"'),
            "harus dikutip: {sel}"
        );
        assert!(
            sel.contains(", prompt=v2"),
            "koma harus tetap di dalam kutip: {sel}"
        );

        // Kutip ganda di dalam nilai digandakan (aturan CSV RFC 4180).
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn describe_aman_untuk_csv() {
        assert_eq!(Value::Missing.describe(), "null");
        assert_eq!(Value::Number(42).describe(), "42");
        assert!(!Value::Text("a,b".into()).describe().contains(",b,"));
    }
}
