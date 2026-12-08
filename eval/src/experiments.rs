//! Harness eksperimen **E0–E6** (D2) — satu perintah untuk seluruh bab 5.
//!
//! Penomoran mengikuti `docs/06` §2. Sebelumnya kode ini memakai E1 untuk baseline dan
//! E4 untuk preprocessing, sehingga tabel di kode tidak cocok dengan tabel di naskah —
//! jenis kesalahan yang paling sulit dilacak saat menulis BAB 5.
//!
//! ## Mengapa harness, bukan lima skrip terpisah
//!
//! Eksperimen skripsi mudah menjadi tidak dapat dibandingkan: setiap kali dijalankan,
//! parameter (prompt, model, preprocessing) bisa berbeda tanpa tercatat. Akibatnya tabel
//! BAB 5 tidak dapat dipertanggungjawabkan.
//!
//! Modul ini memaksa setiap percobaan menyimpan **manifest**: waktu, versi prompt, model,
//! jumlah dokumen, dan kondisi lingkungan (Tesseract ada/tidak). Manifest ditulis ke
//! `eval/experiments/<kode>-<timestamp>/manifest.json` bersama `report.md`, `metrics.csv`,
//! dan `details.csv`, sehingga tabel di skripsi dapat dilacak kembali ke berkasnya.
//!
//! | Kode | Pertanyaan penelitian | Cara menjalankan |
//! |---|---|---|
//! | E0 | akurasi dasar (pembanding internal, tidak masuk `docs/06`) | `eval run` |
//! | E1 | kualitas OCR: mentah vs preprocessing (CER/WER) | `eval compare --texts tesseract,tesseract-pre` |
//! | E2 | prompt v1 vs v2 | `eval compare --provider openai --prompts v1,v2` |
//! | E3 | model A vs model B (F1, token, biaya) | `eval compare --provider openai --models a,b` |
//! | E4 | sumber teks (sintetis vs OCR) & jalur masukan (teks vs multimodal) | `eval compare --texts synthetic,tesseract` atau `--inputs teks,gambar` |
//! | E5 | validasi V1–V8 aktif vs dimatikan | `eval compare --validate on,off` |
//! | E6 | kalibrasi ambang keyakinan | `eval calibrate` |
//! | E6b | ketahanan berkas buruk | `eval robustness` |
//!
//! ## Kejujuran yang dijaga
//!
//! - E2/E3 hanya bermakna bila memakai provider sungguhan; dengan `mock` hasilnya
//!   **identik** dan harness menuliskan peringatan itu di laporan.
//! - E1/E4 menuntut Tesseract; bila tidak ada, eksperimen ditandai `skipped` beserta
//!   alasannya — bukan dilewati diam-diam.
//! - E5 tidak boleh dilaporkan hanya sebagai "F1 turun". Yang diukur adalah berapa kesalahan
//!   aritmatika yang lolos ke tahap simpan ketika validasi dimatikan.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Konfigurasi satu percobaan (satu baris tabel BAB 5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunConfig {
    /// Kode eksperimen (`E0`…`E6`, `E6b`).
    pub code: String,
    /// Label singkat untuk tabel, mis. `prompt=v2, model=gpt-4o-mini`.
    pub label: String,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub ocr: String,
    /// `mock` | `fixture` | `real` — menentukan cara keluaran LLM diperoleh.
    pub mode: String,
}

impl RunConfig {
    /// Nama folder aman untuk label (tanpa spasi/slash).
    pub fn slug(&self) -> String {
        let bersih: String = self
            .label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let rapat = bersih
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        format!("{}-{}", self.code.to_lowercase(), rapat)
    }
}

/// Hasil ringkas satu percobaan — inilah yang dibandingkan.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunResult {
    pub config: Option<RunConfig>,
    pub documents: usize,
    pub documents_exact: usize,
    /// Dokumen yang tidak ikut dievaluasi (berkas tak terbaca, citra ditolak, provider
    /// gagal). Wajib ikut dilaporkan: F1 dari 20 dokumen berbeda maknanya dengan F1 dari
    /// 24 dokumen, dan pembaca tabel tidak bisa tahu tanpa kolom ini.
    #[serde(default)]
    pub skipped: usize,
    /// F1 mikro atas seluruh field.
    pub f1_micro: f64,
    /// Presisi auto-accept — metrik inti E6 (kalibrasi).
    pub auto_accept_precision: Option<f64>,
    pub auto_accept_total: usize,
    pub auto_accept_wrong: usize,
    pub fields_correct: usize,
    pub fields_total: usize,
    /// Total token yang dilaporkan provider (0 bila provider tidak melaporkan).
    #[serde(default)]
    pub tokens_used: i64,
    /// Rata-rata latensi panggilan LLM per dokumen (ms).
    #[serde(default)]
    pub mean_latency_ms: f64,
    /// Rata-rata CER teks masukan (E1). `None` bila tidak diukur.
    #[serde(default)]
    pub mean_cer: Option<f64>,
    /// Rata-rata WER teks masukan (E1).
    #[serde(default)]
    pub mean_wer: Option<f64>,
    /// Asal teks masukan (`text-layer`/`tesseract`/`synthetic`), dipisah koma bila campur.
    #[serde(default)]
    pub ocr_source: Option<String>,
    /// E5 — temuan kritis yang seharusnya muncul (dari validasi penuh).
    #[serde(default)]
    pub blocking_total: usize,
    /// E5 — temuan kritis yang dibiarkan lolos ke penyimpanan.
    #[serde(default)]
    pub blocking_leaked: usize,
    /// Catatan penting yang harus muncul di laporan (mis. "provider mock").
    /// `#[serde(default)]`: manifest uji lama bisa saja belum memuatnya.
    #[serde(default)]
    pub notes: Vec<String>,
    /// E7 — dokumen mendesak menurut ground truth. `#[serde(default)]` supaya manifest
    /// lama (sebelum fitur prioritas) tetap terbaca; 0 berarti "tidak diukur".
    #[serde(default)]
    pub urgent_truth: usize,
    /// E7 — dokumen mendesak yang berhasil dideteksi sistem.
    #[serde(default)]
    pub urgent_detected: usize,
    /// E7 — dokumen normal yang salah disebut mendesak.
    #[serde(default)]
    pub urgent_false: usize,
    /// E7 — dokumen normal menurut ground truth.
    #[serde(default)]
    pub normal_truth: usize,
    /// Skor dokumen **terendah** pada percobaan ini.
    ///
    /// Dilaporkan karena 200/200 auto-accept tidak bisa ditafsirkan tanpa tahu di mana
    /// letak batasnya: kalau skor terendah 0,95, ambang 0,85 lolos dengan sisa ruang;
    /// kalau terendah 0,86, kesimpulannya berbeda (satu selisih kecil bisa mengubah
    /// keputusan seluruh dokumen). Tanpa angka ini, E6 hanya menunjukkan hasil, bukan
    /// seberapa dekat hasil itu ke ambang.
    #[serde(default)]
    pub score_min: Option<f64>,
    /// Skor dokumen **tertinggi**.
    #[serde(default)]
    pub score_max: Option<f64>,
    /// Jumlah dokumen yang skornya < 1,0 (tidak sempurna menurut skoring internal).
    /// Inilah dasar kalimat "skor tidak identik 1,000" di laporan.
    #[serde(default)]
    pub score_below_one: usize,
}

impl RunResult {
    /// Rentang skor dokumen dalam bentuk siap cetak (`"0.871 – 1.000"`), atau `None`
    /// bila tidak ada skor sama sekali. Dipakai laporan agar tidak ada yang perlu
    /// menebak rentangnya.
    ///
    /// Dipakai uji; `clippy` tanpa target uji menganggapnya mati, jadi diperbolehkan eksplisit.
    #[allow(dead_code)]
    pub fn score_range(&self) -> Option<String> {
        match (self.score_min, self.score_max) {
            (Some(a), Some(b)) => Some(format!("{a:.3} – {b:.3}")),
            _ => None,
        }
    }

    /// Persentase dokumen yang seluruh field-nya tepat.
    pub fn exact_rate(&self) -> f64 {
        if self.documents == 0 {
            0.0
        } else {
            self.documents_exact as f64 / self.documents as f64
        }
    }
}

/// Manifest lengkap: konfigurasi + kondisi lingkungan + hasil.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub code: String,
    pub label: String,
    pub started_at: String,
    pub finished_at: String,
    pub dataset: String,
    pub documents: usize,
    pub config: RunConfig,
    /// Kondisi lingkungan yang mempengaruhi hasil dan wajib dicatat di BAB 4.
    pub environment: Environment,
    pub result: RunResult,
    /// Peringatan otomatis (provider mock, Tesseract hilang, dst.). `default` agar manifest
    /// lama tanpa bagian ini tetap terbaca.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Kondisi lingkungan saat percobaan dijalankan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Environment {
    pub os: String,
    pub tesseract_available: bool,
    pub poppler_available: bool,
    /// Versi prompt yang benar-benar dimuat (bukan yang diminta).
    pub prompt_version: String,
    pub app_version: String,
}

impl Environment {
    /// Deteksi lingkungan. Semua pemeriksaan bersifat "tidak ada = false", bukan galat:
    /// eksperimen harus tetap dapat dijalankan tanpa Tesseract (mode mock).
    pub async fn detect(prompt_version: &str) -> Environment {
        Environment {
            os: std::env::consts::OS.to_string(),
            // Keberadaan biner diperiksa lewat PATH, tanpa menjalankannya (cepat & aman).
            tesseract_available: which("tesseract"),
            poppler_available: which("pdftoppm"),
            prompt_version: prompt_version.to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// Peringatan yang wajib muncul bila lingkungan tidak mendukung klaim hasil.
    pub fn warnings(&self, mode: &str) -> Vec<String> {
        let mut w = Vec::new();
        if mode == "real" && !self.tesseract_available {
            w.push(
                "Tesseract tidak terdeteksi: dokumen scan/foto tidak dapat diproses. Hasil \
                 hanya mencerminkan PDF digital."
                    .to_string(),
            );
        }
        if !self.poppler_available {
            w.push(
                "Poppler (pdftoppm) tidak terdeteksi: PDF hasil pindai tidak dapat dirasterisasi."
                    .to_string(),
            );
        }
        w
    }
}

fn which(bin: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    // String PATHEXT harus hidup selama `exts` dipakai: `split(';')` meminjam buffer
    // sementara. Sebelumnya nilai sementara itu dibuang di akhir ekspresi `if` dan
    // peminjaman `exts` menjadi menggantung (build gagal).
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string());
    let exts: Vec<&str> = if cfg!(windows) {
        pathext.split(';').collect()
    } else {
        vec![""]
    };
    std::env::split_paths(&path).any(|dir| {
        exts.iter().any(|ext| {
            let p = if ext.is_empty() {
                dir.join(bin)
            } else {
                dir.join(format!("{bin}{ext}"))
            };
            p.is_file()
        })
    })
}

/// Baris tabel perbandingan untuk laporan Markdown.
pub fn comparison_table(rows: &[RunResult]) -> String {
    // Kolom biaya/latensi hanya muncul bila ada token yang dilaporkan — pada provider
    // `mock` kolom kosong hanya menambah lebar tabel tanpa isi.
    let ada_token = rows.iter().any(|r| r.tokens_used > 0);
    // Kolom teks muncul bila ada percobaan yang mengukur CER atau menyebut sumber teks —
    // tanpa kolom ini, tabel E1 tidak bisa membedakan "OCR bagus" dari "teks sintetis".
    let ada_teks = rows
        .iter()
        .any(|r| r.mean_cer.is_some() || r.ocr_source.is_some());
    // Kolom E5 hanya muncul bila ada temuan kritis — pada data yang bersih kolom ini
    // seluruhnya "0/0" dan tidak memberi informasi apa pun.
    let ada_e5 = rows.iter().any(|r| r.blocking_total > 0);
    // Kolom "dilewati" hanya muncul bila ada dokumen yang benar-benar terlewat.
    let ada_lewati = rows.iter().any(|r| r.skipped > 0);
    // Kolom prioritas hanya muncul bila percobaannya memang mengukur prioritas (manifest
    // lama tidak punya angkanya; kolom kosong akan terbaca seolah hasilnya nol).
    let ada_prioritas = rows.iter().any(|r| r.urgent_truth > 0);

    let mut out = String::new();
    out.push_str("| Percobaan | Dokumen | Dokumen tepat | F1 mikro | Presisi auto-accept |");
    // Urutan kolom opsional di sini **harus** sama dengan urutan penyisipan nilai di bawah
    // (Dilewati → Asal teks/CER/WER → Kritis → Token). Bila berbeda, sel bergeser satu
    // kolom dan tabel tetap "terlihat sah" — kesalahan yang mustahil terlihat tanpa dicocokkan.
    if ada_lewati {
        out.push_str(" Dilewati |");
    }
    if ada_teks {
        out.push_str(" Asal teks | CER | WER |");
    }
    if ada_e5 {
        out.push_str(" Kritis tertahan |");
    }
    if ada_token {
        out.push_str(" Token | ms/dok |");
    }
    if ada_prioritas {
        out.push_str(" Recall mendesak | Presisi mendesak |");
    }
    out.push('\n');
    out.push_str("|---|---:|---:|---:|---:|");
    if ada_prioritas {
        out.push_str("---:|---:|");
    }
    if ada_lewati {
        out.push_str("---:|");
    }
    if ada_teks {
        out.push_str("---|---:|---:|");
    }
    if ada_e5 {
        out.push_str("---:|");
    }
    if ada_token {
        out.push_str("---:|---:|");
    }
    out.push('\n');
    for r in rows {
        let label = r
            .config
            .as_ref()
            .map(|c| c.label.clone())
            .unwrap_or_else(|| "(tanpa label)".into());
        let prec = r
            .auto_accept_precision
            .map(|p| format!("{p:.3}"))
            .unwrap_or_else(|| "—".into());
        out.push_str(&format!(
            "| {} | {} | {:.1}% | {:.3} | {} |",
            label,
            r.documents,
            r.exact_rate() * 100.0,
            r.f1_micro,
            prec
        ));
        if ada_lewati {
            // Kosong bila tidak ada, bukan "0": nol dan "tidak diukur" berbeda makna.
            if r.skipped == 0 {
                out.push_str(" — |");
            } else {
                out.push_str(&format!(" {} |", r.skipped));
            }
        }
        if ada_teks {
            out.push_str(&format!(
                " {} | {} | {} |",
                r.ocr_source.as_deref().unwrap_or("—"),
                r.mean_cer
                    .map(|c| format!("{c:.3}"))
                    .unwrap_or_else(|| "—".into()),
                r.mean_wer
                    .map(|w| format!("{w:.3}"))
                    .unwrap_or_else(|| "—".into())
            ));
        }
        if ada_e5 {
            // Persentase, bukan "0 dari N": pembaca tabel perlu tahu apakah validasi
            // benar-benar menahan kesalahan pada percobaan ini.
            let label = if r.blocking_total == 0 {
                "— (tidak ada)".to_string()
            } else {
                format!(
                    "{:.0}% ({}/{})",
                    (1.0 - r.blocking_leaked as f64 / r.blocking_total as f64) * 100.0,
                    r.blocking_total.saturating_sub(r.blocking_leaked),
                    r.blocking_total
                )
            };
            out.push_str(&format!(" {label} |"));
        }
        if ada_token {
            out.push_str(&format!(" {} | {:.0} |", r.tokens_used, r.mean_latency_ms));
        }
        if ada_prioritas {
            // Persen recall/presisi; "—" bila penyebutnya nol — bukan 0%, yang justru
            // berarti "gagal mendeteksi".
            let recall = if r.urgent_truth == 0 {
                "—".to_string()
            } else {
                format!(
                    "{:.1}%",
                    r.urgent_detected as f64 / r.urgent_truth as f64 * 100.0
                )
            };
            let disebut = r.urgent_detected + r.urgent_false;
            let presisi = if disebut == 0 {
                "—".to_string()
            } else {
                format!("{:.1}%", r.urgent_detected as f64 / disebut as f64 * 100.0)
            };
            out.push_str(&format!(" {recall} | {presisi} |"));
        }
        out.push('\n');
    }
    out
}

/// Tafsir otomatis: kalimat yang harus dibaca sebelum menyimpulkan.
///
/// Ditulis sebagai fungsi (bukan komentar di laporan) agar peringatan yang sama muncul
/// di setiap percobaan — termasuk ketika hasilnya terlihat "terlalu bagus".
pub fn interpret(rows: &[RunResult]) -> Vec<String> {
    let mut notes = Vec::new();

    if rows.iter().any(|r| {
        r.config
            .as_ref()
            .map(|c| c.provider == "mock" || c.mode == "fixture")
            .unwrap_or(false)
    }) {
        notes.push(
            "Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini \
             adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian \
             di tabel BAB 5."
                .to_string(),
        );
    }

    if rows.iter().any(|r| r.f1_micro >= 0.999 && r.documents > 0) {
        notes.push(
            "Ada percobaan dengan F1 = 1.000. Periksa apakah dataset yang dievaluasi hanya \
             PDF digital (teks lapisan digital, tanpa OCR): bila ya, angka ini mengukur \
             kemampuan parser, bukan ketahanan OCR."
                .to_string(),
        );
    }

    let dilewati: Vec<&RunResult> = rows
        .iter()
        .filter(|r| {
            r.config
                .as_ref()
                .map(|c| c.mode == "skipped")
                .unwrap_or(false)
        })
        .collect();
    if !dilewati.is_empty() {
        notes.push(format!(
            "{} percobaan dilewati (baris bertanda `skipped`), umumnya karena Tesseract tidak \
             terpasang. Sel kosong itu harus tetap dilaporkan di BAB 5 — bukan dihapus dari tabel.",
            dilewati.len()
        ));
    }

    // Dokumen yang terlewat di tengah percobaan (berkas tak terbaca, citra ditolak provider,
    // PDF terenkripsi) mengubah penyebut F1. Tanpa catatan ini, pembaca membandingkan F1
    // dari 20 dokumen dengan F1 dari 24 dokumen seolah setara.
    let terlewat: usize = rows.iter().map(|r| r.skipped).sum();
    if terlewat > 0 {
        notes.push(format!(
            "{terlewat} dokumen tidak ikut dievaluasi (kolom `Dilewati`). Bandingkan F1 hanya \
             antar-baris dengan jumlah dokumen yang sama, dan sebutkan alasannya di BAB 5; \
             dokumen yang gagal diproses adalah temuan ketahanan, bukan alasan menghapusnya \
             dari laporan."
        ));
    }

    // Baris yang dilewati tidak boleh ikut perbandingan "semua F1 identik".
    let f1s: Vec<f64> = rows
        .iter()
        .filter(|r| {
            r.config
                .as_ref()
                .map(|c| c.mode != "skipped")
                .unwrap_or(true)
        })
        .map(|r| r.f1_micro)
        .collect();
    if f1s.len() >= 2 && f1s.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-9) {
        notes.push(
            "Seluruh percobaan menghasilkan F1 identik. Pada mode mock/fixture ini normal \
             (keluaran deterministik); bila terjadi pada provider sungguhan, berarti variabel \
             yang diubah tidak berpengaruh — periksa apakah parameter benar-benar diteruskan \
             ke provider."
                .to_string(),
        );
    }

    // E5: validasi dimatikan → kesalahan kritis tersimpan. Ini temuan, bukan sekadar data.
    if rows.iter().any(|r| r.blocking_leaked > 0) {
        notes.push(
            "Ada percobaan dengan **validasi dimatikan**: temuan kritis lolos ke penyimpanan. \
             Itulah angka yang diminta `docs/06` untuk E5 — laporkan sebagai jumlah kesalahan \
             aritmatika yang tersimpan tanpa validasi, bukan sebagai penurunan F1."
                .to_string(),
        );
    }
    if rows.iter().any(|r| {
        r.ocr_source
            .as_deref()
            .map(|s| s.contains("synthetic"))
            .unwrap_or(false)
    }) {
        notes.push(
            "Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah \
             batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini \
             tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR."
                .to_string(),
        );
    }

    if rows
        .iter()
        .any(|r| r.auto_accept_total > 0 && r.auto_accept_wrong > 0)
    {
        notes.push(
            "Ada PO yang diterima otomatis padahal field kritisnya salah. Ini temuan terpenting \
             untuk E5: naikkan ambang `auto_accept` atau perbaiki aturan validasi."
                .to_string(),
        );
    }

    notes
}

/// Folder keluaran satu percobaan.
pub fn run_dir(base: &Path, config: &RunConfig) -> PathBuf {
    base.join("experiments").join(config.slug())
}

/// Tulis manifest + laporan perbandingan.
pub fn write_outputs(dir: &Path, manifest: &Manifest, rows: &[RunResult]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;

    let json = serde_json::to_string_pretty(manifest).map_err(std::io::Error::other)?;
    std::fs::write(dir.join("manifest.json"), json)?;

    let mut md = String::new();
    md.push_str(&format!(
        "# Percobaan {} — {}\n\n",
        manifest.code, manifest.label
    ));
    md.push_str(&format!(
        "Dijalankan: {} → {}\n\n",
        manifest.started_at, manifest.finished_at
    ));
    md.push_str(&format!(
        "Dataset: `{}` ({} dokumen)\n\n",
        manifest.dataset, manifest.documents
    ));
    md.push_str("## Konfigurasi\n\n| Parameter | Nilai |\n|---|---|\n");
    md.push_str(&format!("| Provider | `{}` |\n", manifest.config.provider));
    md.push_str(&format!("| Model | `{}` |\n", manifest.config.model));
    md.push_str(&format!("| Prompt | `{}` |\n", manifest.config.prompt));
    md.push_str(&format!("| OCR | `{}` |\n", manifest.config.ocr));
    md.push_str(&format!("| Mode | `{}` |\n\n", manifest.config.mode));

    md.push_str("## Lingkungan\n\n");
    md.push_str(&format!("- OS: `{}`\n", manifest.environment.os));
    md.push_str(&format!(
        "- Tesseract: {}\n",
        if manifest.environment.tesseract_available {
            "tersedia"
        } else {
            "**tidak tersedia**"
        }
    ));
    md.push_str(&format!(
        "- Poppler: {}\n\n",
        if manifest.environment.poppler_available {
            "tersedia"
        } else {
            "**tidak tersedia**"
        }
    ));

    if !manifest.warnings.is_empty() {
        md.push_str("## Peringatan\n\n");
        for w in &manifest.warnings {
            md.push_str(&format!("- ⚠ {w}\n"));
        }
        md.push('\n');
    }

    md.push_str("## Hasil\n\n");
    md.push_str(&comparison_table(rows));

    let tafsir = interpret(rows);
    if !tafsir.is_empty() {
        md.push_str("\n## Tafsir wajib\n\n");
        for t in &tafsir {
            md.push_str(&format!("- {t}\n"));
        }
    }

    std::fs::write(dir.join("report.md"), md)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(label: &str, provider: &str, mode: &str) -> RunConfig {
        RunConfig {
            code: "E1".into(),
            label: label.into(),
            provider: provider.into(),
            model: "m".into(),
            prompt: "v2".into(),
            ocr: "mock".into(),
            mode: mode.into(),
        }
    }

    fn hasil(label: &str, f1: f64, total: usize, wrong: usize) -> RunResult {
        RunResult {
            config: Some(cfg(label, "openai", "real")),
            documents: 10,
            documents_exact: 8,
            f1_micro: f1,
            auto_accept_precision: if total == 0 {
                None
            } else {
                Some((total - wrong) as f64 / total as f64)
            },
            auto_accept_total: total,
            auto_accept_wrong: wrong,
            fields_correct: 40,
            fields_total: 45,
            tokens_used: 12_000,
            mean_latency_ms: 1450.0,
            notes: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn manifest_lama_tanpa_field_baru_tetap_terbaca() {
        // Manifest yang dibuat sebelum ada `skipped` tidak boleh gagal dibaca — kalau gagal,
        // seluruh riwayat percobaan hilang dan `eval experiments` menganggapnya rusak.
        let lama = r#"{
            "documents": 24,
            "documents_exact": 20,
            "f1_micro": 0.93,
            "auto_accept_precision": 0.95,
            "auto_accept_total": 20,
            "auto_accept_wrong": 1,
            "fields_correct": 100,
            "fields_total": 108,
            "notes": []
        }"#;
        let r: RunResult = serde_json::from_str(lama).expect("manifest lama harus terbaca");
        assert_eq!(r.documents, 24);
        assert_eq!(r.skipped, 0);
        assert!(r.blocking_total == 0 && r.tokens_used == 0);
        // Setelah ditulis ulang, field baru muncul; pembaca lama mengabaikannya.
        let baru = serde_json::to_string(&r).unwrap();
        assert!(baru.contains("skipped"));
    }

    #[test]
    fn slug_aman_untuk_nama_folder() {
        let c = cfg("prompt=v2, model=gpt-4o mini", "openai", "real");
        let s = c.slug();
        assert!(s.starts_with("e1-"));
        assert!(!s.contains(' '));
        assert!(!s.contains(','));
        assert!(!s.contains('='));
        assert!(s.is_ascii());
    }

    #[test]
    fn kolom_dilewati_hanya_muncul_saat_ada_yang_dilewati() {
        // Tanpa dokumen terlewat, kolom "Dilewati" hanya menambah lebar tabel.
        let bersih = comparison_table(&[hasil("a", 0.9, 5, 0)]);
        assert!(!bersih.contains("Dilewati"), "kolom harus absen: {bersih}");

        // Dengan dokumen terlewat, jumlahnya wajib tampil — F1 dari 20 dokumen tidak sama
        // artinya dengan F1 dari 24 dokumen.
        let mut ada = hasil("b", 0.8, 5, 1);
        ada.skipped = 4;
        let tabel = comparison_table(&[ada]);
        assert!(tabel.contains("Dilewati"), "kolom harus ada: {tabel}");
        assert!(tabel.contains("| 4 |"), "jumlah 4 harus tampil: {tabel}");

        // Jumlah sel per baris harus sama dengan jumlah kolom header: kolom baru mudah
        // membuat sel bergeser, dan tabel bergeser tetap "terlihat sah".
        let baris: Vec<&str> = tabel.lines().filter(|l| l.starts_with("| ")).collect();
        let kolom = baris[0].matches('|').count();
        for b in &baris {
            assert_eq!(b.matches('|').count(), kolom, "sel tidak sejajar: {b}");
        }
        // Dokumen terlewat wajib disebut di tafsir, bukan hanya di tabel.
        assert!(
            interpret(&[hasil("a", 0.9, 5, 0)]).is_empty(),
            "tanpa dokumen terlewat tidak boleh ada tafsir soal dilewati"
        );
        let mut tafsir_rows = hasil("b", 0.8, 5, 1);
        tafsir_rows.skipped = 4;
        assert!(interpret(&[tafsir_rows])
            .iter()
            .any(|n| n.contains("tidak ikut dievaluasi")));
    }

    #[test]
    fn exact_rate_menghindari_pembagian_nol() {
        let mut r = hasil("x", 0.5, 0, 0);
        r.documents = 0;
        r.documents_exact = 0;
        assert_eq!(r.exact_rate(), 0.0);
    }

    #[test]
    fn tabel_perbandingan_memuat_semua_baris() {
        let rows = vec![hasil("prompt=v1", 0.8, 5, 1), hasil("prompt=v2", 0.9, 5, 0)];
        let t = comparison_table(&rows);
        assert!(t.contains("prompt=v1"));
        assert!(t.contains("prompt=v2"));
        assert!(t.contains("0.800"));
        assert!(t.contains("0.900"));
        // presisi auto-accept: 4/5 = 0.800
        assert!(t.contains("0.800"));
    }

    #[test]
    fn tafsir_menandai_provider_mock() {
        let mut r = hasil("baseline", 0.8, 0, 0);
        r.config = Some(cfg("baseline", "mock", "fixture"));
        let notes = interpret(&[r]);
        assert!(notes.iter().any(|n| n.contains("mock")));
    }

    #[test]
    fn tafsir_menandai_f1_sempurna() {
        let notes = interpret(&[hasil("a", 1.0, 0, 0)]);
        assert!(
            notes.iter().any(|n| n.contains("F1 = 1.000")),
            "F1 sempurna harus diberi peringatan tafsir"
        );
    }

    #[test]
    fn tafsir_menandai_hasil_identik() {
        let notes = interpret(&[hasil("a", 0.9, 0, 0), hasil("b", 0.9, 0, 0)]);
        assert!(notes.iter().any(|n| n.contains("identik")));
    }

    #[test]
    fn tafsir_menandai_auto_accept_salah() {
        let notes = interpret(&[hasil("a", 0.9, 10, 2)]);
        assert!(
            notes.iter().any(|n| n.contains("diterima otomatis")),
            "salah terima otomatis harus disorot"
        );
    }

    #[test]
    fn rentang_skor_dilaporkan_apa_adanya() {
        // Regresi: laporan dulu hanya memuat presisi 100% tanpa menyebut di mana skornya
        // berada. Dua percobaan dengan presisi sama bisa punya risiko berbeda jauh.
        let mut r = hasil("a", 0.90, 10, 0);
        assert_eq!(r.score_range(), None, "belum ada skor → tidak dikarang");

        r.score_min = Some(0.8712);
        r.score_max = Some(1.0);
        r.score_below_one = 3;
        assert_eq!(r.score_range().as_deref(), Some("0.871 – 1.000"));

        // Hasil nol tetap dilaporkan sebagai 0,000 — bukan dianggap "belum diukur".
        let nol = hasil("b", 0.0, 0, 0);
        let mut nol = nol;
        nol.score_min = Some(0.0);
        nol.score_max = Some(0.0);
        assert_eq!(nol.score_range().as_deref(), Some("0.000 – 0.000"));
    }

    #[test]
    fn tabel_perbandingan_memuat_kolom_prioritas_hanya_bila_diukur() {
        // Kolom yang selalu muncul tetapi selalu "—" membuat tabel lebih ramai tanpa
        // informasi; kolom yang muncul tanpa header akan menggeser semua sel.
        let tanpa = hasil("a", 0.9, 5, 0);
        let md = comparison_table(std::slice::from_ref(&tanpa));
        assert!(
            !md.contains("mendesak"),
            "kolom prioritas tidak relevan: {md}"
        );

        let mut dengan = hasil("b", 0.9, 5, 0);
        dengan.urgent_truth = 4;
        dengan.urgent_detected = 3;
        dengan.urgent_false = 1;
        dengan.normal_truth = 6;
        let md = comparison_table(&[dengan]);
        assert!(md.contains("Recall mendesak"), "{md}");
        // 3/4 = 75.0%, presisi 3/(3+1) = 75.0%
        assert!(md.contains("75.0%"), "{md}");
    }

    #[test]
    fn tidak_ada_tafsir_palsu_saat_semua_baik() {
        let notes = interpret(&[hasil("a", 0.87, 10, 0)]);
        assert!(
            notes.is_empty(),
            "jangan menakut-nakuti tanpa alasan: {notes:?}"
        );
    }

    #[test]
    fn peringatan_lingkungan_tanpa_tesseract() {
        let env = Environment {
            os: "linux".into(),
            tesseract_available: false,
            poppler_available: false,
            prompt_version: "v2".into(),
            app_version: "0.1.0".into(),
        };
        let w = env.warnings("real");
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("Tesseract"));
        // Mode mock tidak butuh Tesseract: jangan beri peringatan menyesatkan.
        assert_eq!(env.warnings("mock").len(), 1);
    }

    #[test]
    fn manifest_ditulis_lengkap() {
        let dir = std::env::temp_dir().join(format!("po-eval-manifest-{}", std::process::id()));
        let rows = vec![hasil("prompt=v2", 0.9, 5, 0)];
        let manifest = Manifest {
            code: "E2".into(),
            label: "prompt=v2".into(),
            started_at: "2026-12-02T10:00:00".into(),
            finished_at: "2026-12-02T10:00:05".into(),
            dataset: "data/synthetic/documents".into(),
            documents: 10,
            config: cfg("prompt=v2", "openai", "real"),
            environment: Environment {
                os: "linux".into(),
                tesseract_available: true,
                poppler_available: true,
                prompt_version: "v2".into(),
                app_version: "0.1.0".into(),
            },
            result: rows[0].clone(),
            warnings: vec!["contoh peringatan".into()],
        };
        write_outputs(&dir, &manifest, &rows).unwrap();

        let json = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(json.contains("\"prompt\""));
        assert!(json.contains("E2"));

        let md = std::fs::read_to_string(dir.join("report.md")).unwrap();
        assert!(md.contains("# Percobaan E2"));
        assert!(md.contains("Tesseract: tersedia"));
        assert!(md.contains("contoh peringatan"));
        assert!(md.contains("| Percobaan |"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn which_tidak_menemukan_biner_palsu() {
        assert!(!which("biner-yang-pasti-tidak-ada-xyz"));
    }
}
