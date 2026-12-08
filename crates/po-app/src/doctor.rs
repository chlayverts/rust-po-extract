//! Pemeriksaan kesiapan lingkungan (`po-app doctor`).
//!
//! Tujuan praktis: sebelum demo sidang, satu perintah ini memberi tahu apa yang belum
//! siap. Setiap pemeriksaan menghasilkan status **OK / PERINGATAN / GAGAL** beserta cara
//! memperbaikinya — bukan hanya "error".

use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Warn => "PERINGATAN",
            Status::Fail => "GAGAL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: String,
    pub status: Status,
    pub detail: String,
    pub fix: Option<String>,
}

/// Jalankan semua pemeriksaan dan cetak hasilnya. Mengembalikan `false` bila ada GAGAL.
pub async fn run(database_url: &str) -> anyhow::Result<bool> {
    let mut checks = Vec::new();

    checks.push(check_rust_version().await);
    checks.push(check_command("pdftotext", &["-v"], "Poppler (PDF digital & scan)").await);
    checks.push(check_command("tesseract", &["--version"], "Tesseract (OCR)").await);
    checks.push(check_tessdata());
    checks.push(check_env("LLM_PROVIDER"));
    checks.push(check_api_key());
    checks.push(check_upload_dir());
    checks.push(check_database(database_url).await);
    checks.push(check_prompts());
    checks.push(check_dataset());

    let mut any_fail = false;
    println!("{:<46} {:<12} {}", "PEMERIKSAAN", "STATUS", "KETERANGAN");
    println!("{}", "-".repeat(100));
    for c in &checks {
        if c.status == Status::Fail {
            any_fail = true;
        }
        println!(
            "{:<46} {:<12} {}",
            truncate(&c.name, 46),
            c.status.label(),
            truncate(&c.detail, 90)
        );
    }

    let fixes: Vec<&Check> = checks.iter().filter(|c| c.fix.is_some()).collect();
    if !fixes.is_empty() {
        println!("\nCara memperbaiki:");
        for c in fixes {
            println!("  • {}: {}", c.name, c.fix.as_deref().unwrap_or(""));
        }
    }

    let warn = checks.iter().filter(|c| c.status == Status::Warn).count();
    println!(
        "\nringkasan: {} OK, {} peringatan, {} gagal",
        checks.iter().filter(|c| c.status == Status::Ok).count(),
        warn,
        checks.iter().filter(|c| c.status == Status::Fail).count()
    );

    Ok(!any_fail)
}

async fn check_rust_version() -> Check {
    let out = Command::new("rustc")
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .await;

    match out {
        Ok(o) if o.status.success() => Check {
            name: "Toolchain Rust".into(),
            status: Status::Ok,
            detail: String::from_utf8_lossy(&o.stdout).trim().to_string(),
            fix: None,
        },
        // Di dalam container, `rustc` memang sengaja tidak ada: image produksi hanya
        // membawa biner hasil build. Sebelumnya pemeriksaan ini GAGAL di sana, sehingga
        // `po-app doctor` — alat yang paling tepat untuk memastikan image sehat — selalu
        // keluar dengan kode 4 dan tidak bisa dipakai sebagai uji asap.
        _ if Path::new("/.dockerenv").exists() => Check {
            name: "Toolchain Rust".into(),
            status: Status::Ok,
            detail: "tidak ada — wajar di dalam container (biner sudah dibuild)".into(),
            fix: None,
        },
        _ => Check {
            name: "Toolchain Rust".into(),
            status: Status::Fail,
            detail: "rustc tidak ditemukan di PATH".into(),
            fix: Some("pasang dari https://rustup.rs".into()),
        },
    }
}

async fn check_command(cmd: &str, args: &[&str], label: &str) -> Check {
    let out = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;

    match out {
        Ok(_) => {
            let version = Command::new(cmd)
                .args(args)
                .stdin(Stdio::null())
                .output()
                .await
                .ok()
                .map(|o| {
                    // Beberapa alat menulis versi ke stderr (tesseract).
                    let mut s = String::from_utf8_lossy(&o.stdout).to_string();
                    if s.trim().is_empty() {
                        s = String::from_utf8_lossy(&o.stderr).to_string();
                    }
                    s.lines().next().unwrap_or("").trim().to_string()
                })
                .unwrap_or_default();

            Check {
                name: label.into(),
                status: Status::Ok,
                detail: if version.is_empty() {
                    format!("{cmd} tersedia")
                } else {
                    version
                },
                fix: None,
            }
        }
        Err(_) => Check {
            name: label.into(),
            status: Status::Warn,
            detail: format!("{cmd} tidak ditemukan (boleh dilewati bila memakai mock)"),
            fix: Some(install_hint(cmd)),
        },
    }
}

fn install_hint(cmd: &str) -> String {
    match cmd {
        "tesseract" => "Ubuntu: sudo apt install tesseract-ocr tesseract-ocr-ind | macOS: brew install tesseract tesseract-lang"
            .into(),
        "pdftotext" => "Ubuntu: sudo apt install poppler-utils | macOS: brew install poppler".into(),
        _ => String::new(),
    }
}

fn check_tessdata() -> Check {
    let prefix = std::env::var("TESSDATA_PREFIX").ok();
    match prefix {
        None => Check {
            name: "TESSDATA_PREFIX".into(),
            status: Status::Warn,
            detail: "belum diset; Tesseract memakai lokasi bawaan".into(),
            fix: Some("set TESSDATA_PREFIX ke folder berisi ind.traineddata".into()),
        },
        Some(p) => {
            let ind = Path::new(&p).join("ind.traineddata").exists();
            let eng = Path::new(&p).join("eng.traineddata").exists();
            if ind && eng {
                Check {
                    name: "Berkas bahasa Tesseract".into(),
                    status: Status::Ok,
                    detail: format!("ind.traineddata + eng.traineddata ditemukan di {p}"),
                    fix: None,
                }
            } else {
                Check {
                    name: "Berkas bahasa Tesseract".into(),
                    status: Status::Fail,
                    detail: format!("tidak lengkap di {p} (ind: {ind}, eng: {eng})"),
                    fix: Some(
                        "unduh ind.traineddata dari https://github.com/tesseract-ocr/tessdata"
                            .into(),
                    ),
                }
            }
        }
    }
}

fn check_env(key: &str) -> Check {
    match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => Check {
            name: format!("{key}"),
            status: Status::Ok,
            detail: v,
            fix: None,
        },
        _ => Check {
            name: format!("{key}"),
            status: Status::Warn,
            detail: "belum diset (default: mock)".into(),
            fix: Some(format!("set {key}=mock di .env untuk demo tanpa internet")),
        },
    }
}

fn check_api_key() -> Check {
    let provider = std::env::var("LLM_PROVIDER").unwrap_or_else(|_| "mock".into());
    let (key_name, ok) = match provider.as_str() {
        "openai" => ("OPENAI_API_KEY", std::env::var("OPENAI_API_KEY").is_ok()),
        "gemini" => ("GEMINI_API_KEY", std::env::var("GEMINI_API_KEY").is_ok()),
        "groq" => ("GROQ_API_KEY", std::env::var("GROQ_API_KEY").is_ok()),
        _ => {
            return Check {
                name: "API key LLM".into(),
                status: Status::Ok,
                detail: "provider mock — tidak memerlukan API key".into(),
                fix: None,
            }
        }
    };

    if ok {
        Check {
            name: "API key LLM".into(),
            status: Status::Ok,
            detail: format!("{key_name} tersedia ({provider})"),
            fix: None,
        }
    } else {
        Check {
            name: "API key LLM".into(),
            status: Status::Fail,
            detail: format!("LLM_PROVIDER={provider} tetapi {key_name} kosong"),
            fix: Some(format!(
                "isi {key_name} di .env, atau set LLM_PROVIDER=mock"
            )),
        }
    }
}

fn check_upload_dir() -> Check {
    let dir = std::env::var("UPLOAD_DIR").unwrap_or_else(|_| "./data/uploads".into());
    let created = std::fs::create_dir_all(&dir).is_ok();
    Check {
        name: "Folder unggahan".into(),
        status: if created { Status::Ok } else { Status::Fail },
        detail: dir,
        fix: if created {
            None
        } else {
            Some("periksa izin tulis folder".into())
        },
    }
}

async fn check_database(url: &str) -> Check {
    // Cek tanpa membuat file baru: hanya apakah URL valid & (bila file) bisa dibuka.
    let path = url.strip_prefix("sqlite://").unwrap_or(url);
    let exists = Path::new(path).exists();

    Check {
        name: "Database".into(),
        status: if exists { Status::Ok } else { Status::Warn },
        detail: if exists {
            format!("{path} ditemukan")
        } else {
            format!("{path} belum ada — jalankan `po-app migrate`")
        },
        fix: if exists {
            None
        } else {
            Some("cargo run -p po-app -- migrate".into())
        },
    }
}

fn check_prompts() -> Check {
    let mut found = Vec::new();
    for v in ["v1", "v2"] {
        let p = Path::new("prompts").join(format!("extract_{v}.md"));
        if p.exists() {
            found.push(v);
        }
    }
    if found.is_empty() {
        Check {
            name: "Template prompt".into(),
            status: Status::Fail,
            detail: "prompts/extract_v1.md atau v2.md tidak ditemukan".into(),
            fix: Some("jalankan dari akar repo".into()),
        }
    } else {
        Check {
            name: "Template prompt".into(),
            status: Status::Ok,
            detail: format!("tersedia: {}", found.join(", ")),
            fix: None,
        }
    }
}

fn check_dataset() -> Check {
    let dir = Path::new("data/synthetic/documents");
    if !dir.exists() {
        return Check {
            name: "Dataset sintetis".into(),
            status: Status::Warn,
            detail: "belum dibangun".into(),
            fix: Some("python3 tools/dataset/build.py".into()),
        };
    }
    let n = std::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .count()
        })
        .unwrap_or(0);
    Check {
        name: "Dataset sintetis".into(),
        status: if n > 0 { Status::Ok } else { Status::Warn },
        detail: format!("{n} dokumen di data/synthetic/documents"),
        fix: if n > 0 {
            None
        } else {
            Some("python3 tools/dataset/build.py".into())
        },
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{t}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_aman() {
        assert_eq!(truncate("abc", 5), "abc");
        assert_eq!(truncate("abcdef", 3).chars().count(), 3);
    }

    #[test]
    fn label_status() {
        assert_eq!(Status::Ok.label(), "OK");
        assert_eq!(Status::Warn.label(), "PERINGATAN");
        assert_eq!(Status::Fail.label(), "GAGAL");
    }

    #[test]
    fn hint_pemasangan_tidak_kosong_untuk_alat_utama() {
        assert!(install_hint("tesseract").contains("tesseract"));
        assert!(install_hint("pdftotext").contains("poppler"));
        assert!(install_hint("lain").is_empty());
    }
}
