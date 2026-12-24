//! # po-app
//!
//! Titik masuk aplikasi. Dua kelompok perintah:
//!
//! - **Penyiapan**: `migrate`, `seed`, `seed-synthetic`, `check`, `status`, `doctor`
//! - **Ekstraksi**: `extract` (OCR → LLM → validasi → skor → simpan)
//!
//! - **Web**: `serve` (Axum + SSR, plus JSON API untuk Leptos)
//! - **Pengguna**: `create-user`
//!
//! Seluruh jalur penelitian tetap dapat dijalankan lewat CLI. Ini disengaja: antarmuka
//! web tidak boleh menjadi satu-satunya jalan untuk mereproduksi hasil eksperimen.
//!
//! Modul-modulnya tinggal di `lib.rs` (lihat alasannya di sana): uji integrasi perlu
//! merakit router web tanpa membuka port.
#![forbid(unsafe_code)]

use po_app::{cli, config, doctor, pipeline, web};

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

        Command::ExtractQueue {
            limit,
            dry_run,
            prompt,
        } => {
            run_extract_queue(&cfg, limit, dry_run, &prompt).await?;
        }

        Command::Serve { bind } => {
            run_serve(&cfg, bind.as_deref()).await?;
        }

        Command::HashPassword { password } => {
            let password = password
                .filter(|p| !p.trim().is_empty())
                .or_else(|| std::env::var("PO_PASSWORD").ok())
                .context("kata sandi tidak diberikan: pakai --password atau set PO_PASSWORD")?;
            let hash = po_auth::hash_password(&password).map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("{hash}");
        }

        Command::CreateUser {
            email,
            name,
            role,
            password,
        } => {
            run_create_user(&cfg, &email, &name, &role, password.as_deref()).await?;
        }
        Command::Users => {
            run_users(&cfg).await?;
        }
        Command::ResetPassword { email, password } => {
            run_reset_password(&cfg, &email, password.as_deref()).await?;
        }
        Command::RetryFailed => {
            run_retry_failed(&cfg).await?;
        }
    }

    Ok(())
}

/// Implementasi perintah `extract-queue`: proses antrean unggahan.
async fn run_extract_queue(
    cfg: &config::Config,
    limit: i64,
    dry_run: bool,
    prompt_version: &str,
) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    let pending = po_db::repo::pending_uploads(&pool, limit).await?;
    // Job yang gagal sesaat dijadwalkan ulang oleh `finish_job_gagal`; worker memungutnya
    // begitu jedanya lewat. Tanpa langkah ini, jadwal ulang itu tidak pernah dijalankan
    // siapa pun — janji di database yang tidak ditepati.
    let ulang = po_db::repo::perlu_dicoba_ulang(&pool, limit).await?;

    if pending.is_empty() && ulang.is_empty() {
        println!("✔ antrean kosong — tidak ada berkas unggahan yang belum diekstraksi");
        return Ok(());
    }

    if !pending.is_empty() {
        println!("▶ {} berkas baru di antrean\n", pending.len());
    }
    if !ulang.is_empty() {
        println!(
            "↻ {} berkas dicoba ulang (kegagalan sebelumnya)\n",
            ulang.len()
        );
    }

    let mut files: Vec<std::path::PathBuf> = Vec::with_capacity(pending.len() + ulang.len());
    for att in &pending {
        let full = std::path::Path::new(&cfg.upload_dir).join(&att.file_path);
        println!(
            "  #{:<3} {:<40} {:>7} KB  {}",
            att.id,
            att.file_name.as_str(),
            att.size_bytes / 1024,
            if full.exists() {
                ""
            } else {
                "(hilang dari disk)"
            }
        );
        if full.exists() {
            files.push(full);
        }
    }
    for item in &ulang {
        let full = std::path::Path::new(&cfg.upload_dir).join(&item.file_path);
        println!(
            "  #{:<3} {:<40} percobaan ke-{}{}",
            item.attachment_id,
            item.file_name.as_str(),
            item.kegagalan + 1,
            if full.exists() {
                ""
            } else {
                "  (hilang dari disk)"
            }
        );
        if full.exists() {
            files.push(full);
        }
    }

    if files.is_empty() {
        eprintln!("\n✘ tidak ada berkas yang dapat diproses (semua hilang dari folder unggahan)");
        return Ok(());
    }

    println!();
    run_extract(cfg, &files, dry_run, false, false, prompt_version).await?;

    if !dry_run {
        println!(
            "\n✔ antrean diproses. Tinjau hasilnya di: po-app serve → http://localhost:3000/po?status=needs_review"
        );
    }
    Ok(())
}

/// Implementasi perintah `serve`.
async fn run_serve(cfg: &config::Config, bind_override: Option<&str>) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    // Bersihkan sesi kedaluwarsa saat start agar tabel tidak menggelembung.
    match po_auth::purge_expired(&pool).await {
        Ok(n) if n > 0 => tracing::info!(jumlah = n, "sesi kedaluwarsa dibersihkan"),
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "gagal membersihkan sesi kedaluwarsa"),
    }

    // Peringatan jujur: akun contoh dari seed memakai kata sandi placeholder.
    let contoh: i64 = match sqlx::query_as::<_, (i64,)>(
        "SELECT COUNT(*) FROM users WHERE email LIKE '%@example.com'",
    )
    .fetch_one(&pool)
    .await
    {
        Ok((n,)) => n,
        Err(e) => {
            tracing::warn!(error = %e, "gagal menghitung akun contoh");
            0
        }
    };

    if contoh > 0 {
        eprintln!(
            "⚠  {contoh} akun contoh (@example.com) masih ada; kata sandinya placeholder dan tidak dapat dipakai masuk.\n   Buat akun nyata sebelum demo:\n   PO_PASSWORD='...' po-app create-user --email admin@pengadaan.local --name Administrator --role admin"
        );
    }

    // Aset runtime dibaca relatif terhadap direktori kerja. Bila salah satunya hilang,
    // gejalanya baru muncul belakangan dan tidak menunjuk penyebabnya: halaman tampil
    // tanpa gaya (CSS 404) atau pratinjau dokumen JPEG gagal (500). Periksa saat start.
    for (nama, jalur) in [
        ("STATIC_DIR", po_app::web::static_dir()),
        ("prompts", "prompts".to_string()),
        ("templates/blank.pdf", "templates/blank.pdf".to_string()),
    ] {
        if !std::path::Path::new(&jalur).exists() {
            tracing::warn!(
                aset = nama,
                jalur = %jalur,
                "aset runtime tidak ditemukan — jalankan dari akar repo, atau setel STATIC_DIR"
            );
        }
    }

    // Satu konstruktor untuk `serve` dan uji integrasi: mustahil keduanya berbeda setelan.
    if cfg.trust_proxy {
        println!("• X-Forwarded-For dipercaya (TRUST_PROXY=1): pembatas login per klien asli");
    }
    // `REDIS_URL` yang salah tulis adalah kesalahan konfigurasi, bukan gangguan sesaat:
    // lebih baik gagal start dengan pesan jelas daripada diam-diam berjalan dengan
    // pembatas per-proses sementara operator mengira sudah bersama.
    let state = po_app::app_state_dengan_pembatas(
        pool,
        cfg.ocr_engine.clone(),
        cfg.llm_model.clone(),
        cfg.upload_dir.clone(),
        cfg.trust_proxy,
        cfg.redis_url.as_deref(),
    )
    .context("REDIS_URL tidak dapat dipakai")?;
    match &cfg.redis_url {
        Some(_) => println!(
            "• pembatas login bersama di Redis (REDIS_URL): tahan restart dan antarreplika"
        ),
        None => println!(
            "• pembatas login di memori proses (REDIS_URL kosong): benar untuk satu proses, \
             hilang saat restart"
        ),
    }
    let bind = bind_override.unwrap_or(&cfg.bind_addr);
    // Salah setel keamanan harus berisik saat start, bukan ditemukan saat audit.
    if let Some(pesan) =
        config::peringatan_cookie_secure(bind, po_app::web::auth_mw::secure_aktif())
    {
        eprintln!("⚠  {pesan}");
    }
    web::server::serve(state, bind).await
}

/// Implementasi perintah `create-user`.
async fn run_create_user(
    cfg: &config::Config,
    email: &str,
    name: &str,
    role: &str,
    password: Option<&str>,
) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    let role = po_auth::Role::parse(role)
        .ok_or_else(|| anyhow::anyhow!("peran '{role}' tidak dikenal (admin|staf|pimpinan)"))?;

    // Kata sandi dari argumen meninggalkan jejak di riwayat shell; env lebih aman.
    let password = match password {
        Some(p) if !p.trim().is_empty() => p.to_string(),
        _ => std::env::var("PO_PASSWORD")
            .context("kata sandi tidak diberikan: pakai --password atau set PO_PASSWORD")?,
    };

    let id = po_auth::create_user(&pool, email, name, &password, role)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    println!("✔ pengguna dibuat: id {id}, {email} ({})", role.as_str());
    if role == po_auth::Role::Pimpinan {
        println!("  Peran pimpinan hanya dapat melihat data — tidak bisa mengoreksi PO.");
    }
    Ok(())
}

/// Implementasi perintah `users`.
async fn run_users(cfg: &config::Config) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    let daftar = po_auth::list_users(&pool)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    if daftar.is_empty() {
        println!("belum ada pengguna.");
        println!("Buat akun dengan: po-app create-user --email ... --name ... --role admin");
        return Ok(());
    }

    // Label kolom terakhir ditulis di dalam format string: `clippy::print_literal`
    // menolak literal yang dipasangkan dengan `{}` kosong.
    println!(
        "{:<4} {:<34} {:<22} {:<10} {:<6} dibuat",
        "id", "email", "nama", "peran", "aktif"
    );
    println!("{}", "-".repeat(104));
    for u in &daftar {
        let aktif = if u.is_active { "ya" } else { "tidak" };
        println!(
            "{:<4} {:<34} {:<22} {:<10} {:<6} {}",
            u.id, u.email, u.name, u.role, aktif, u.created_at
        );
    }
    println!("\n{} pengguna", daftar.len());
    Ok(())
}

/// Implementasi perintah `reset-password`.
async fn run_reset_password(
    cfg: &config::Config,
    email: &str,
    password: Option<&str>,
) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    // Sama seperti `create-user`: argumen meninggalkan jejak di riwayat shell, env tidak.
    let password = match password {
        Some(p) if !p.trim().is_empty() => p.to_string(),
        _ => std::env::var("PO_PASSWORD")
            .context("kata sandi tidak diberikan: pakai --password atau set PO_PASSWORD")?,
    };

    let hasil = po_auth::reset_password(&pool, email, &password)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    // `id` sengaja tidak dicetak: email sudah `UNIQUE`, jadi id tidak menambah
    // informasi apa pun bagi operator — ia hanya menambah satu baris identitas di log.
    println!(
        "✔ kata sandi disetel ulang untuk {}",
        email.trim().to_lowercase()
    );
    println!(
        "  sesi lama dicabut: {} — perangkat yang sudah masuk harus masuk lagi",
        hasil.sessions_revoked
    );
    Ok(())
}

/// Implementasi perintah `retry-failed`.
///
/// Job yang gagal **final** tidak dipungut worker lagi — itu disengaja, supaya berkas
/// yang tidak bisa diproses tidak memutar antrean selamanya. Perintah ini memberi satu
/// kesempatan lagi atas keputusan operator, misalnya setelah API key diperbaiki.
async fn run_retry_failed(cfg: &config::Config) -> Result<()> {
    let pool = po_db::connect(&cfg.database_url).await?;
    po_db::run_migrations(&pool).await?;

    let jumlah = po_db::repo::jadwalkan_ulang_gagal(&pool).await?;
    if jumlah == 0 {
        println!("✔ tidak ada job ekstraksi gagal final yang perlu dijadwalkan ulang");
        println!("  (job yang masih menunggu jadwal otomatis diproses worker sendiri)");
    } else {
        println!("▶ {jumlah} job dijadwalkan ulang");
        println!("  worker memprosesnya dalam ≤10 detik; pantau dengan:");
        println!("  docker compose logs -f worker");
    }
    Ok(())
}

/// Catat penolakan precheck sebagai job gagal **final**.
///
/// Tanpa baris job, lampiran tetap dianggap "belum pernah diekstrak" oleh worker dan
/// dipungut berulang-ulang. Kegagalan di sini hanya diperingatkan: satu berkas yang gagal
/// dicatat tidak boleh menghentikan proses berkas lain dalam antrean yang sama.
async fn catat_penolakan(pool: &sqlx::SqlitePool, file: &std::path::Path, pesan: &str) {
    let hasil: Result<(), String> = async {
        let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
        let sha = pipeline::sha256_hex(&bytes);
        let job = po_db::repo::create_job(
            pool,
            file.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("berkas"),
            &file.display().to_string(),
            &sha,
            bytes.len() as i64,
        )
        .await
        .map_err(|e| e.to_string())?;
        po_db::repo::finish_job_gagal(pool, job, pesan, false)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    .await;
    if let Err(e) = hasil {
        eprintln!("⚠ gagal mencatat penolakan: {e}");
    }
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
    //
    // Template WAJIB disuntikkan ke provider lewat `provider_from_config_with_prompt`.
    // Versi sebelumnya memuat template hanya untuk dicetak versinya, lalu membangun
    // provider lewat `provider_from_config` yang membuang template — sehingga
    // `--prompt v1` diam-diam memakai prompt bawaan dan perbandingan E2 lewat CLI
    // mengukur prompt yang sama dua kali.
    let prompt = po_llm::prompt::load(std::path::Path::new("prompts"), prompt_version)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    tracing::debug!(version = %prompt.version, "template prompt dimuat");

    let llm = po_llm::provider_from_config_with_prompt(
        &cfg.llm_provider,
        Some(&cfg.llm_model),
        po_llm::LlmOptions::default(),
        Some(prompt.clone()),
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

        // Pemeriksaan awal E6 juga di sini, bukan hanya di `run_job`.
        //
        // Tahap ini memanggil OCR lebih dulu untuk menampilkan progres. Tanpa precheck,
        // berkas terenkripsi menghasilkan galat OCR mentah ("pdftotext gagal: Couldn't
        // find trailer dictionary"), berkas dilewati, dan **tidak ada baris job** —
        // sedangkan antrean mencari "lampiran tanpa job". Akibatnya berkas itu dipungut
        // worker setiap putaran, selamanya, tanpa jejak yang bisa ditindaklanjuti.
        if let po_core::robustness::Precheck::Rejected { code, message } =
            po_core::robustness::precheck_path(file)
        {
            eprintln!("✘ ditolak [{code}]: {message}");
            if let Some(pool) = &pool {
                catat_penolakan(pool, file, &message).await;
            }
            continue;
        }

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
            std::fs::write(&out, &text)
                .with_context(|| format!("gagal menulis {}", out.display()))?;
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
            match pipeline::run_job(
                pool,
                file,
                ocr.as_ref(),
                llm.as_ref(),
                thresholds,
                today,
                &prompt.version,
            )
            .await
            {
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
                Err(pipeline::PipelineError::Rejected { code, message }) => {
                    eprintln!("✘ ditolak [{code}]: {message}");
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
            println!("    [{}] {} — {}", f.code, f.field, f.message);
        }
    }

    if print_json {
        match serde_json::to_string_pretty(&analysis.po) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("  gagal serialisasi JSON: {e}"),
        }
    }
}
