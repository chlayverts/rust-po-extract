//! # po-app
//!
//! Titik masuk aplikasi. Dua kelompok perintah:
//!
//! - **Penyiapan**: `migrate`, `seed`, `seed-synthetic`, `check`, `status`, `doctor`
//! - **Ekstraksi**: `extract` (OCR → LLM → validasi → skor → simpan)
//!
//! Lapisan web (Axum + Leptos) baru dibangun pada Fase C (`docs/05` §3). Sampai saat itu,
//! seluruh jalur penelitian dapat dijalankan lewat CLI — ini disengaja: membuktikan
//! akurasi lebih penting daripada membangun antarmuka lebih dulu.

mod cli;
mod config;
mod doctor;
mod pipeline;

use anyhow::{Context, Result};
use chrono::Local;
use clap::Parser;
use cli::{Cli, Command};
use po_core::confidence::Thresholds;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    config::init_tracing(&cli.log_level);

    let cfg = config::Config::from_env()?;
    tracing::debug!(database_url = %cfg.database_url, "konfigurasi dimuat");

    match cli.command {
        Command::Migrate => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            println!("✔ migrasi selesai: {}", cfg.database_url);
        }

        Command::Seed => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            let sql = std::fs::read_to_string(&cfg.seed_file)
                .with_context(|| format!("tidak bisa membaca {}", cfg.seed_file))?;
            po_db::migrate::run_schema(&pool, &sql).await?;
            println!("✔ data contoh dimuat dari {}", cfg.seed_file);
        }

        Command::SeedSynthetic => {
            let pool = po_db::connect(&cfg.database_url).await?;
            po_db::run_migrations(&pool).await?;
            let sql = std::fs::read_to_string(&cfg.synthetic_seed_file).with_context(|| {
                format!(
                    "tidak bisa membaca {}. Jalankan dulu: python3 tools/dataset/build.py",
                    cfg.synthetic_seed_file
                )
            })?;
            po_db::migrate::run_schema(&pool, &sql).await?;
            println!("✔ dataset sintetis dimuat dari {}", cfg.synthetic_seed_file);
        }

        Command::Check => {
            let pool = po_db::connect(&cfg.database_url).await?;
            let missing = po_db::migrate::verify_schema(&pool).await?;
            if missing.is_empty() {
                println!(
                    "✔ semua tabel ada ({} tabel)",
                    po_db::migrate::EXPECTED_TABLES.len()
                );
            } else {
                println!("✘ tabel hilang: {missing:?}");
                std::process::exit(2);
            }
            cli::print_counts(&pool).await?;
        }

        Command::Status => {
            let pool = po_db::connect(&cfg.database_url).await?;
            cli::print_status(&pool).await?;
        }

        Command::Doctor => {
            let ok = doctor::run(&cfg.database_url).await?;
            if !ok {
                std::process::exit(4);
            }
        }

        Command::Extract {
            files,
            dry_run,
            json,
            dump_text,
            prompt,
        } => {
            run_extract(&cfg, &files, dry_run, json, dump_text, &prompt).await?;
        }

        Command::Serve => {
            eprintln!(
                "Server web belum tersedia pada tahap ini (Fase C).\n\
                 Yang sudah ada:\n\
                 \x20 po-app doctor | migrate | seed | seed-synthetic | check | status\n\
                 \x20 po-app extract <berkas> [--dry-run] [--json] [--dump-text]\n\
                 \x20 cargo test --workspace\n\
                 \x20 cargo run -p eval -- --provider mock"
            );
            std::process::exit(3);
        }
    }

    Ok(())
}

/// Implementasi perintah `extract`.
async fn run_extract(
    cfg: &config::Config,
    files: &[std::path::PathBuf],
    dry_run: bool,
    print_json: bool,
    dump_text: bool,
    prompt_version: &str,
) -> Result<()> {
    // 1. Mesin OCR
    let ocr = po_ocr::engine_from_config(&cfg.ocr_engine, cfg.tessdata.as_deref())
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if ocr.name() == "mock" {
        println!("• OCR: mock (hasil tidak berasal dari Tesseract)");
    }

    // 2. Provider LLM + template prompt
    let prompt = po_llm::prompt::load(std::path::Path::new("prompts"), prompt_version)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    tracing::debug!(version = %prompt.version, "template prompt dimuat");

    let llm = po_llm::provider_from_config(
        &cfg.llm_provider,
        Some(&cfg.llm_model),
        po_llm::LlmOptions::default(),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("• LLM: {} ({})", llm.name(), llm.model());
    println!("• Prompt: {}", prompt.version);

    // 3. Database (boleh dilewati dengan --dry-run)
    let pool = if dry_run {
        None
    } else {
        let pool = po_db::connect(&cfg.database_url).await?;
        po_db::run_migrations(&pool).await?;
        config::ensure_upload_dir(&cfg.upload_dir)?;
        Some(pool)
    };

    let thresholds = Thresholds::default();
    let today = Local::now().date_naive();

    for file in files {
        if !file.exists() {
            eprintln!("✘ tidak ditemukan: {}", file.display());
            continue;
        }
        println!("\n▶ {}", file.display());

        // Teks OCR ditampilkan/di-dump terpisah agar kesalahan OCR bisa dibedakan dari
        // kesalahan LLM saat menganalisis error (E-OCR vs E-HALL di docs/06 §4).
        let (text, conf) = match pipeline::run_ocr(file, ocr.as_ref()).await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("✘ OCR gagal: {e}");
                continue;
            }
        };
        println!(
            "  OCR: {} karakter, keyakinan {}",
            text.trim().chars().count(),
            conf.map(|c| format!("{:.0}%", c * 100.0))
                .unwrap_or_else(|| "n/a".to_string())
        );

        if dump_text {
            let out = file.with_extension("ocr.txt");
            std::fs::write(&out, &text).with_context(|| format!("gagal menulis {}", out.display()))?;
            println!("  teks OCR → {}", out.display());
        }

        if dry_run {
            // Tanpa DB, tetap jalankan LLM agar operator bisa menilai hasilnya.
            let out = llm
                .extract(&text)
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let analysis = pipeline::analyze_output(
                &out,
                conf,
                thresholds,
                &po_core::ValidationContext::new(today),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
            print_analysis(&analysis, print_json);
        } else if let Some(pool) = &pool {
            match pipeline::run_job(pool, file, ocr.as_ref(), llm.as_ref(), thresholds, today).await {
                Ok(outcome) => {
                    println!(
                        "  job #{} → {} · skor {:.2} · {} kritis, {} peringatan · {} field · {} ms",
                        outcome.job_id,
                        outcome.status,
                        outcome.overall_score,
                        outcome.critical_findings,
                        outcome.warnings,
                        outcome.fields,
                        outcome.elapsed_ms
                    );
                    if let Some(po_id) = outcome.po_id {
                        println!("  tersimpan sebagai PO id {po_id}");
                    } else {
                        println!("  tidak disimpan otomatis → menunggu review operator");
                    }
                }
                Err(e) => eprintln!("✘ {e}"),
            }
        }
    }

    if dry_run {
        println!("\n(dry-run: tidak ada yang ditulis ke database)");
    }
    Ok(())
}

fn print_analysis(analysis: &pipeline::Analysis, print_json: bool) {
    println!(
        "  status: {} · skor {:.2} · {} kritis, {} peringatan",
        analysis.status(),
        analysis.overall_score,
        analysis.summary.critical,
        analysis.summary.warnings
    );

    if analysis.po.po_number.is_some() || !analysis.po.items.is_empty() {
        println!(
            "  PO {} · {} item · total {}",
            analysis.po.po_number.as_deref().unwrap_or("-"),
            analysis.po.items.len(),
            analysis.po.total_or_zero()
        );
    }

    let perlu: Vec<_> = analysis.fields_needing_review();
    if !perlu.is_empty() {
        println!("  field perlu dicek:");
        for (path, score) in perlu.iter().take(8) {
            println!(
                "    - {:<26} {} ({:.0}%) — {}",
                path,
                score.decision.label(),
                score.score * 100.0,
                score.reason
            );
        }
        if perlu.len() > 8 {
            println!("    … dan {} field lainnya", perlu.len() - 8);
        }
    }

    if !analysis.findings.is_empty() {
        println!("  temuan validasi:");
        for f in &analysis.findings {
            println!(
                "    [{}] {} — {}",
                f.code,
                f.field,
                f.message
            );
        }
    }

    if print_json {
        match serde_json::to_string_pretty(&analysis.po) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("  gagal serialisasi JSON: {e}"),
        }
    }
}
