//! Pemuatan template prompt dari folder `prompts/` (versi terpisah dari kode).
//!
//! Prompt adalah **variabel eksperimen** (E2 di `docs/06` §2), jadi ia tinggal di berkas
//! teks yang bisa diberi versi, bukan di dalam string Rust. Setiap hasil ekstraksi mencatat
//! `prompt_version` agar tabel BAB 5 bisa ditelusuri ke prompt yang menghasilkannya.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Prompt siap pakai: bagian sistem & bagian pengguna.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptPair {
    /// Versi prompt, mis. `v1`, `v2`.
    pub version: String,
    pub system: String,
    /// Template bagian pengguna, masih berisi `{{OCR_TEXT}}`.
    pub user_template: String,
}

impl PromptPair {
    /// Isi template dengan teks OCR.
    ///
    /// Placeholder yang tidak ditemukan **tidak** menggagalkan proses: teks OCR ditempel
    /// di akhir. Lebih baik prompt yang sedikit berbeda daripada pipeline berhenti karena
    /// salah mengedit template.
    pub fn render(&self, ocr_text: &str) -> String {
        if self.user_template.contains(PLACEHOLDER) {
            self.user_template.replace(PLACEHOLDER, ocr_text)
        } else {
            format!("{}\n\nTEKS OCR:\n{ocr_text}", self.user_template.trim_end())
        }
    }
}

/// Placeholder teks OCR di dalam template.
pub const PLACEHOLDER: &str = "{{OCR_TEXT}}";

/// Parse berkas template menjadi [`PromptPair`].
///
/// Format berkas (lihat `prompts/extract_v1.md`):
/// ```text
/// <!-- komentar diabaikan -->
/// ## SYSTEM
/// ...isi system prompt...
/// ## USER
/// ...isi user prompt, boleh berisi {{OCR_TEXT}}...
/// ```
pub fn parse_template(version: &str, content: &str) -> Result<PromptPair, String> {
    // Buang komentar HTML (<!-- ... -->) agar tidak ikut terkirim ke model.
    let mut cleaned = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find("<!--") {
        cleaned.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    cleaned.push_str(rest);

    // Buang judul tingkat-1 di awal (judul berkas), pertahankan `##`/`###`.
    let body: String = cleaned
        .lines()
        .filter(|l| !l.trim_start().starts_with("# "))
        .collect::<Vec<_>>()
        .join("\n");

    let sys_idx = body
        .find("## SYSTEM")
        .ok_or_else(|| format!("prompt {version}: bagian '## SYSTEM' tidak ditemukan"))?;
    let user_idx = body
        .find("## USER")
        .ok_or_else(|| format!("prompt {version}: bagian '## USER' tidak ditemukan"))?;

    if user_idx < sys_idx {
        return Err(format!(
            "prompt {version}: '## USER' harus berada setelah '## SYSTEM'"
        ));
    }

    let system = body[sys_idx + "## SYSTEM".len()..user_idx]
        .trim()
        .to_string();
    let user_template = body[user_idx + "## USER".len()..].trim().to_string();

    if system.is_empty() {
        return Err(format!("prompt {version}: bagian SYSTEM kosong"));
    }
    if user_template.is_empty() {
        return Err(format!("prompt {version}: bagian USER kosong"));
    }

    Ok(PromptPair {
        version: version.to_string(),
        system,
        user_template,
    })
}

/// Muat template dari folder prompt. Urutan pencarian: `dir`, lalu `dir/../prompts`,
/// agar berfungsi baik dijalankan dari akar repo maupun dari dalam crate.
pub fn load(dir: &Path, version: &str) -> Result<PromptPair, String> {
    let file = format!("extract_{version}.md");
    let mut candidates: Vec<PathBuf> = vec![dir.join(&file), dir.join("prompts").join(&file)];
    candidates.push(PathBuf::from("prompts").join(&file));

    for path in &candidates {
        if let Ok(content) = std::fs::read_to_string(path) {
            return parse_template(version, &content);
        }
    }

    Err(format!(
        "prompt '{version}' tidak ditemukan. Dicari di: {}",
        candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# Prompt ekstraksi PO — versi 9
# baris judul ini harus dibuang

<!-- komentar ini tidak boleh terkirim ke model -->

## SYSTEM

Anda adalah mesin ekstraksi.
Keluarkan hanya JSON.

### ATURAN

1. null lebih baik daripada tebakan.

## USER

TEKS OCR:
---
{{OCR_TEXT}}
---
Keluarkan JSON.
"#;

    #[test]
    fn parse_memisahkan_system_dan_user() {
        let p = parse_template("v9", SAMPLE).unwrap();
        assert_eq!(p.version, "v9");
        assert!(p.system.contains("mesin ekstraksi"));
        assert!(p.system.contains("null lebih baik"));
        assert!(p.user_template.contains("{{OCR_TEXT}}"));
        // komentar & judul berkas tidak ikut
        assert!(!p.system.contains("komentar ini"));
        assert!(!p.system.contains("baris judul"));
        assert!(!p.user_template.contains("baris judul"));
        // sub-bagian `###` dipertahankan
        assert!(p.system.contains("### ATURAN"));
    }

    #[test]
    fn render_mengganti_placeholder() {
        let p = parse_template("v9", SAMPLE).unwrap();
        let out = p.render("PURCHASE ORDER PO/2026/00123");
        assert!(out.contains("PURCHASE ORDER PO/2026/00123"));
        assert!(!out.contains("{{OCR_TEXT}}"));
    }

    #[test]
    fn render_tanpa_placeholder_tetap_menyertakan_teks() {
        let p = PromptPair {
            version: "x".into(),
            system: "s".into(),
            user_template: "Keluarkan JSON.".into(),
        };
        let out = p.render("TEKS PO");
        assert!(out.contains("TEKS PO"));
        assert!(out.ends_with("TEKS PO"));
    }

    #[test]
    fn template_tidak_lengkap_ditolak() {
        assert!(parse_template("v1", "## SYSTEM\nisi").is_err()); // tanpa USER
        assert!(parse_template("v1", "## USER\nisi").is_err()); // tanpa SYSTEM
        assert!(parse_template("v1", "## USER\na\n## SYSTEM\nb").is_err()); // urutan salah
        assert!(parse_template("v1", "## SYSTEM\n## USER\nisi").is_err()); // system kosong
    }

    #[test]
    fn placeholder_bernama_konstan() {
        assert_eq!(PLACEHOLDER, "{{OCR_TEXT}}");
    }

    #[test]
    fn muat_prompt_v1_dan_v2_dari_repo() {
        // Jalur relatif tidak bisa dipakai: `cargo test` menjalankan biner test dengan CWD
        // = root crate (`crates/po-llm`), bukan root workspace. Akar repo dibangun dari
        // `CARGO_MANIFEST_DIR` agar test tidak bergantung pada direktori pemanggil.
        let akar = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for v in ["v1", "v2"] {
            match load(&akar.join("prompts"), v) {
                Ok(p) => {
                    assert_eq!(p.version, v);
                    assert!(!p.system.is_empty());
                    assert!(p.render("TEKS").contains("TEKS"));
                }
                Err(e) => panic!("prompt {v} gagal dimuat: {e}"),
            }
        }
    }

    #[test]
    fn prompt_tidak_ada_memberi_pesan_jelas() {
        let err = load(Path::new("prompts"), "v99").unwrap_err();
        assert!(err.contains("v99"));
        assert!(err.contains("tidak ditemukan"));
    }
}
