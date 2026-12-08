//! Provider mock: dua mode, dua tujuan berbeda.
//!
//! ## Mode 1 — [`MockProvider::deterministic`]
//! Mengembalikan JSON hasil *parsing heuristik* atas teks OCR itu sendiri. Tidak ada
//! kecerdasan, tetapi juga tidak ada API key, jaringan, atau biaya. Dipakai untuk:
//! - **unit test pipeline** (status, validasi, penyimpanan),
//! - **demo luring** saat sidang,
//! - **baseline pembanding**: selisih akurasi baseline vs LLM sungguhan menunjukkan
//!   kontribusi nyata model bahasa (argumen kuat di BAB 5).
//!
//! ## Mode 2 — [`MockProvider::with_fixture_doc`] / [`MockProvider::with_fixture_dir`]
//! Membaca `expected.json` dari folder dataset lalu **merusaknya secara terkendali**
//! (menghilangkan field, menggeser digit, menukar satuan) sesuai `perturbation`. Ini
//! memungkinkan menjalankan seluruh alur evaluasi dan mengukur metrik **tanpa memanggil
//! API**, sehingga grafik BAB 5 bisa dibuat di mana pun, kapan pun.
//!
//! Pilih [`MockProvider::with_fixture_doc`] bila pemanggil sudah tahu folder dokumennya
//! (jalur evaluasi selalu begitu): pencarian ditebak dari teks hanya sebagai upaya
//! terakhir, dan tebakan yang gagal akan menggagalkan **seluruh** dokumen — pernah
//! terjadi, dan hasilnya laporan berisi nol dokumen yang terlihat seperti "tidak ada
//! data" alih-alih "pencarian gagal".
//!
//! Kedua mode mengembalikan [`ExtractionOutput`] yang sama bentuknya dengan provider nyata,
//! jadi lapisan di atasnya tidak tahu (dan tidak perlu tahu) mana yang dipakai.

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

use crate::{ExtractionOutput, LlmError, LlmOptions, LlmProvider};

/// Tingkat kerusakan hasil mock (hanya berpengaruh pada mode fixture).
///
/// Sengaja **tanpa** `Eq`: medannya `f64`, dan `f64: Eq` tidak dipenuhi. Derive `Eq` di sini
/// pernah memblokir seluruh build hanya untuk mendapatkan "kesetaraan" yang tidak bermakna
/// untuk angka pecahan — `PartialEq` sudah cukup untuk perbandingan di test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Perturbation {
    /// Peluang satu field dihilangkan (menjadi `null`), 0.0–1.0.
    pub drop_field: f64,
    /// Peluang satu digit pada nominal berubah, 0.0–1.0.
    pub digit_flip: f64,
    /// Peluang satuan dihilangkan, 0.0–1.0.
    pub drop_unit: f64,
}

impl Default for Perturbation {
    fn default() -> Self {
        // Sekitar 90% akurasi nominal, 80% satuan — cukup untuk menguji sistem
        // pengambilan keputusan tanpa membuat semuanya gagal.
        Perturbation {
            drop_field: 0.10,
            digit_flip: 0.10,
            drop_unit: 0.20,
        }
    }
}

impl Perturbation {
    /// Dataset "sempurna": tidak ada rusak sama sekali.
    pub fn none() -> Self {
        Perturbation {
            drop_field: 0.0,
            digit_flip: 0.0,
            drop_unit: 0.0,
        }
    }
}

pub struct MockProvider {
    mode: Mode,
    options: LlmOptions,
}

enum Mode {
    /// Parse heuristik dari teks OCR.
    Deterministic,
    /// Baca `expected.json` di `dir` untuk dokumen yang teksnya disebut `tag`.
    FixtureDir(PathBuf, Perturbation),
    /// Baca `expected.json` langsung di folder dokumen ini — tanpa menebak dari teks.
    FixtureDoc(PathBuf, Perturbation),
}

impl MockProvider {
    /// Mode heuristik: JSON diambil dari teks OCR.
    pub fn deterministic() -> Self {
        MockProvider {
            mode: Mode::Deterministic,
            options: LlmOptions::default(),
        }
    }

    /// Mode fixture untuk **satu folder dokumen** yang sudah diketahui.
    ///
    /// Ini bentuk yang dipakai evaluasi: `expected.json` dibaca langsung, tanpa mencari
    /// dokumen lewat teks OCR. Pencarian lewat teks rapuh — satu perubahan format nomor PO
    /// membuat seluruh percobaan gagal, dan kegagalannya muncul sebagai "0 dokumen".
    pub fn with_fixture_doc(doc_dir: impl Into<PathBuf>, perturbation: Perturbation) -> Self {
        MockProvider {
            mode: Mode::FixtureDoc(doc_dir.into(), perturbation),
            options: LlmOptions::default(),
        }
    }

    /// Mode fixture dengan pencarian dokumen dari teks OCR.
    ///
    /// Dipertahankan untuk pemanggil yang hanya punya teks (mis. perbandingan teks
    /// sintetis vs `source.txt`). Untuk evaluasi, pakai [`MockProvider::with_fixture_doc`].
    pub fn with_fixture_dir(dir: impl Into<PathBuf>, perturbation: Perturbation) -> Self {
        MockProvider {
            mode: Mode::FixtureDir(dir.into(), perturbation),
            options: LlmOptions::default(),
        }
    }

    pub fn with_options(mut self, options: LlmOptions) -> Self {
        self.options = options;
        self
    }
}

#[async_trait]
impl LlmProvider for MockProvider {
    fn name(&self) -> &str {
        "mock"
    }

    fn model(&self) -> &str {
        match &self.mode {
            Mode::Deterministic => "heuristic-v1",
            Mode::FixtureDir(_, _) | Mode::FixtureDoc(_, _) => "fixture-perturbed",
        }
    }

    async fn extract(&self, ocr_text: &str) -> Result<ExtractionOutput, LlmError> {
        let started = std::time::Instant::now();

        let value = match &self.mode {
            Mode::Deterministic => heuristic_extract(ocr_text),
            Mode::FixtureDir(dir, perturbation) => {
                let doc_dir = find_fixture_dir(dir, ocr_text).ok_or_else(|| {
                    LlmError::Config(format!(
                        "mock fixture: tidak menemukan dokumen untuk teks ini di {}",
                        dir.display()
                    ))
                })?;
                let gt = read_ground_truth(&doc_dir)?;
                perturb(gt, *perturbation, &doc_dir)
            }
            Mode::FixtureDoc(doc_dir, perturbation) => {
                let gt = read_ground_truth(doc_dir).map_err(|e| {
                    LlmError::Config(format!("mock fixture ({}): {e}", doc_dir.display()))
                })?;
                perturb(gt, *perturbation, doc_dir)
            }
        };

        let raw = serde_json::to_string_pretty(&value)
            .map_err(|e| LlmError::InvalidJson(e.to_string()))?;

        Ok(ExtractionOutput {
            raw,
            model: self.model().to_string(),
            provider: "mock".to_string(),
            tokens_used: Some((ocr_text.len() / 4) as i64),
            latency_ms: started.elapsed().as_millis() as i64,
            finish_reason: Some("stop".to_string()),
        })
    }
}

// ---------------------------------------------------------------------------
// Mode heuristik
// ---------------------------------------------------------------------------

/// Normalisasi label: buang tanda baca, rapikan spasi, huruf kecil.
fn normalize_label(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Pisahkan satu baris menjadi (label, nilai).
///
/// - Bila ada `:` → label = bagian sebelum titik dua, nilai = sesudahnya.
/// - Bila tidak ada → label = kata-kata di depan sampai kata pertama yang memuat angka
///   (atau kata `Rp`), sisanya nilai.
///
/// Ini menyelesaikan kasus nyata: `TOTAL Rp 1.110.000`, `Subtotal 1.000.000`,
/// `PPN 11% 110.000`, `No. PO : PO/2026/1`.
fn split_label_value(line: &str) -> Option<(String, String)> {
    if let Some(idx) = line.find(':') {
        let label = line[..idx].trim();
        let value = line[idx + 1..].trim();
        if label.is_empty() || value.is_empty() {
            return None;
        }
        return Some((label.to_string(), value.to_string()));
    }

    let mut label_tokens: Vec<&str> = Vec::new();
    let mut value_tokens: Vec<&str> = Vec::new();
    let mut in_value = false;
    for tok in line.split_whitespace() {
        if !in_value && (tok.chars().any(|c| c.is_ascii_digit()) || tok.eq_ignore_ascii_case("rp"))
        {
            in_value = true;
        }
        if in_value {
            value_tokens.push(tok);
        } else {
            label_tokens.push(tok);
        }
    }

    if label_tokens.is_empty() || value_tokens.is_empty() {
        return None;
    }
    Some((label_tokens.join(" "), value_tokens.join(" ")))
}

/// Apakah label cocok dengan salah satu alias? `Exact` didahulukan oleh pemanggil.
fn label_matches(label: &str, aliases: &[&str]) -> bool {
    let l = normalize_label(label);
    aliases.iter().any(|a| {
        let a = normalize_label(a);
        l == a || l.starts_with(&format!("{a} "))
    })
}

fn label_matches_exact(label: &str, aliases: &[&str]) -> bool {
    let l = normalize_label(label);
    aliases.iter().any(|a| normalize_label(a) == l)
}

/// Cari nilai teks untuk label tertentu.
///
/// Dua lintasan: **cocok persis** lebih dulu, baru **awalan**. Tanpa ini, label `total`
/// akan menangkap baris `Subtotal 1.000.000` (bug yang tertangkap oleh pratinjau evaluasi).
fn labeled_text(ocr_text: &str, aliases: &[&str]) -> Option<String> {
    let parsed: Vec<(String, String)> = ocr_text.lines().filter_map(split_label_value).collect();

    for want_exact in [true, false] {
        for (label, value) in &parsed {
            let ok = if want_exact {
                label_matches_exact(label, aliases)
            } else {
                label_matches(label, aliases)
            };
            if ok && !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Cari nominal rupiah untuk label tertentu.
///
/// Token yang memuat `%` dilewati: pada `PPN 11% 110.000`, angka pertama adalah tarif,
/// bukan nominal. Ini bug kedua yang tertangkap pratinjau evaluasi.
fn labeled_amount(ocr_text: &str, aliases: &[&str]) -> Option<i64> {
    let raw = labeled_text(ocr_text, aliases)?;
    for tok in raw.split_whitespace() {
        if tok.contains('%') {
            continue;
        }
        if let Some(v) = po_core::parse_rupiah(tok) {
            let n = v.as_i64();
            if n != 0 {
                return Some(n);
            }
        }
    }
    None
}

/// Ekstraksi heuristik sederhana dari teks OCR.
///
/// Sengaja **tidak** pintar: ini baseline. Yang penting adalah bentuk JSON-nya sama
/// dengan keluaran model sungguhan, sehingga bisa melewati normalisasi & validasi.
pub fn heuristic_extract(ocr_text: &str) -> Value {
    let po_number = labeled_text(ocr_text, &["no po", "nomor po", "po number", "no"])
        .and_then(|v| po_core::normalize::normalize_po_number(&v));

    let po_date = labeled_text(ocr_text, &["tanggal po", "tanggal", "date"])
        .and_then(|v| po_core::date::parse_date_iso(&v));

    // `kepada` = pihak penerima PO (supplier); `dari` = pemesan.
    let supplier_name = labeled_text(ocr_text, &["kepada", "vendor", "supplier"]);
    let npwp = labeled_text(ocr_text, &["npwp"]);
    let buyer_name = labeled_text(ocr_text, &["dari", "buyer", "pemesan"]);

    let subtotal = labeled_amount(ocr_text, &["subtotal", "sub total", "dpp"]);
    let tax_amount = labeled_amount(ocr_text, &["ppn", "vat", "pajak"]);
    let shipping = labeled_amount(
        ocr_text,
        &[
            "ongkos kirim",
            "ongkos",
            "ongkir",
            "shipping",
            "biaya kirim",
        ],
    );
    let discount = labeled_amount(
        ocr_text,
        &["diskon", "potongan", "discount", "potongan harga"],
    );
    // "total" dicocokkan persis lebih dulu sehingga `Subtotal` tidak tertangkap.
    let total_amount = labeled_amount(ocr_text, &["total", "total pembayaran", "grand total"]);

    let items = heuristic_items(ocr_text);

    // Prioritas dibaca dari label yang **tercetak** (banner "SEGERA" atau baris
    // "Prioritas : ..."). Bila tidak ada label sama sekali, hasilnya null — bukan
    // "normal": baseline yang tidak bisa membedakan "tidak disebut" dari "tidak
    // mendesak" akan terlihat sempurna pada dokumen normal tanpa alasan.
    let priority = po_core::priority::read_priority(ocr_text);

    json!({
        "po_number": po_number,
        "po_date": po_date,
        "supplier": {
            "name": supplier_name,
            "npwp": npwp,
            "address": Value::Null,
            "email": Value::Null,
            "phone": Value::Null,
        },
        "buyer": { "name": buyer_name, "npwp": Value::Null },
        "items": items,
        "subtotal": subtotal,
        "tax_rate": if tax_amount.is_some() { json!(0.11) } else { Value::Null },
        "tax_amount": tax_amount,
        "shipping": shipping,
        "discount": discount,
        "total_amount": total_amount,
        "currency": "IDR",
        "payment_terms": labeled_text(ocr_text, &["syarat pembayaran", "syarat", "termin", "payment"]),
        "delivery_date": Value::Null,
        "notes": Value::Null,
        "priority": if priority.mentioned {
            json!(priority.priority.as_str())
        } else {
            Value::Null
        },
    })
}

/// Deteksi baris tabel: `<no> <deskripsi...> <qty> <satuan> <harga> <jumlah>`.
///
/// Bekerja pada baris teks hasil `pdftotext -layout` maupun teks Tesseract. Tidak
/// sempurna — dan itu memang tujuannya: ketidaksempurnaan inilah yang membuat
/// confidence scoring dan review manusia punya pekerjaan.
fn heuristic_items(ocr_text: &str) -> Vec<Value> {
    // Daftar satuan **harus** sejalan dengan `render_po.py` (`UOM_ALIASES`) dan
    // `po_core::normalize::normalize_unit`. Sebelumnya `roll`, `rol`, dan `jerigen`
    // tidak ada di sini, sehingga setiap baris bersatuan itu dilewati — pada dataset 200
    // dokumen itu 87 baris item (9,5%) yang hilang karena daftar yang tidak lengkap,
    // bukan karena OCR atau model. `JERIGEN`/`JRG` juga dipakai katalog dataset
    // (sabun cuci tangan, pembersih lantai), jadi kekurangan ini pasti terulang.
    const UNITS: [&str; 17] = [
        "pcs", "pc", "unit", "units", "meter", "mtr", "m", "buah", "pack", "pak", "box", "dus",
        "rim", "lusin", "roll", "rol", "jerigen",
    ];

    let mut items = Vec::new();

    for line in ocr_text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 5 {
            continue;
        }
        // Harus diawali nomor baris 1–99
        let Ok(line_no) = tokens[0].trim_end_matches('.').parse::<u32>() else {
            continue;
        };
        if line_no == 0 || line_no > 99 {
            continue;
        }

        // Cari token satuan; qty = token tepat sebelumnya
        let unit_pos = tokens
            .iter()
            .position(|t| UNITS.contains(&t.to_lowercase().trim_end_matches('.')));
        let Some(unit_pos) = unit_pos else { continue };
        if unit_pos < 2 {
            continue;
        }

        let qty = match po_core::parse_qty(tokens[unit_pos - 1]) {
            Some(q) => q,
            None => continue,
        };

        // Semua token setelah satuan yang berbentuk angka → harga & jumlah
        let nums: Vec<i64> = tokens[unit_pos + 1..]
            .iter()
            .filter_map(|t| po_core::parse_rupiah(t).map(|r| r.as_i64()))
            .collect();
        if nums.len() < 2 {
            continue;
        }
        let unit_price = nums[0];
        let line_total = *nums.last().unwrap_or(&0);

        let description = tokens[1..unit_pos - 1]
            .join(" ")
            .trim()
            .trim_end_matches(['.', ','])
            .to_string();
        if description.is_empty() {
            continue;
        }

        items.push(json!({
            "line_no": line_no,
            "description": description,
            "qty": qty,
            "unit": tokens[unit_pos].to_lowercase(),
            "unit_price": unit_price,
            "line_total": line_total,
        }));
    }

    items
}

// ---------------------------------------------------------------------------
// Mode fixture
// ---------------------------------------------------------------------------

/// Temukan folder dokumen dari teks OCR.
///
/// Dua cara: (a) teks memuat nomor PO `/YYYY/NNNNN` yang cocok dengan `expected.json`;
/// (b) teks memuat `PO-0001` (id dokumen). Tes berbasis nomor PO lebih kuat karena
/// tidak bergantung pada nama folder.
fn find_fixture_dir(dir: &Path, ocr_text: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();

    // Petunjuk eksplisit: "PO-0007"
    for d in &dirs {
        let id = d.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !id.is_empty() && ocr_text.contains(id) {
            return Some(d.clone());
        }
    }

    // Petunjuk nomor PO
    let needle = ocr_text
        .split_whitespace()
        .find(|t| t.to_uppercase().starts_with("PO/"))
        .map(|t| {
            t.to_uppercase()
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/')
                .to_string()
        });

    if let Some(needle) = needle {
        for d in &dirs {
            if let Ok(gt) = read_ground_truth(d) {
                if gt.get("po_number").and_then(|v| v.as_str()) == Some(needle.as_str()) {
                    return Some(d.clone());
                }
            }
        }
    }

    None
}

fn read_ground_truth(dir: &Path) -> Result<Value, LlmError> {
    let path = dir.join("expected.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| LlmError::Config(format!("{}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| LlmError::Config(format!("{}: {e}", path.display())))
}

/// Rusak nilai JSON secara deterministik berdasarkan path dokumen.
///
/// Deterministik = seed diturunkan dari nama folder, sehingga percobaan bisa diulang
/// (syarat agar grafik BAB 5 konsisten).
fn perturb(gt: Value, p: Perturbation, doc_dir: &Path) -> Value {
    let seed = doc_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| {
            n.bytes()
                .fold(17u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64))
        })
        .unwrap_or(17);

    let mut rng = SimpleRng::new(seed);
    let mut out = gt;

    let fields = [
        "po_number",
        "po_date",
        "subtotal",
        "tax_amount",
        "total_amount",
    ];
    for f in fields {
        if rng.chance(p.drop_field) {
            if let Some(obj) = out.as_object_mut() {
                obj.insert(f.to_string(), Value::Null);
            }
        }
    }

    // Rusak satu digit pada nominal (mensimulasikan E-OCR)
    for f in ["subtotal", "tax_amount", "total_amount"] {
        if rng.chance(p.digit_flip) {
            if let Some(v) = out.get(f).and_then(|v| v.as_i64()) {
                let flipped = flip_digit(v, &mut rng);
                if let Some(obj) = out.as_object_mut() {
                    obj.insert(f.to_string(), json!(flipped));
                }
            }
        }
    }

    // Hilangkan satuan pada sebagian item
    if let Some(items) = out.get_mut("items").and_then(|v| v.as_array_mut()) {
        for item in items.iter_mut() {
            if let Some(obj) = item.as_object_mut() {
                if rng.chance(p.drop_unit) {
                    obj.insert("unit".to_string(), Value::Null);
                }
                if rng.chance(p.digit_flip) {
                    if let Some(price) = obj.get("unit_price").and_then(|v| v.as_i64()) {
                        let flipped = flip_digit(price, &mut rng);
                        obj.insert("unit_price".to_string(), json!(flipped));
                    }
                }
            }
        }
    }

    // Pastikan bentuknya tetap objek lengkap (LLM sungguhan juga mengirim semua kunci)
    if let Some(obj) = out.as_object() {
        let mut new = Map::new();
        for key in [
            "po_number",
            "po_date",
            "supplier",
            "buyer",
            "items",
            "subtotal",
            "tax_rate",
            "tax_amount",
            "shipping",
            "discount",
            "total_amount",
            "currency",
            "payment_terms",
            "delivery_date",
            "notes",
            "priority",
        ] {
            new.insert(
                key.to_string(),
                obj.get(key).cloned().unwrap_or(Value::Null),
            );
        }
        return Value::Object(new);
    }

    out
}

/// Ubah satu digit pada sebuah angka (bukan digit terakhir agar tetap "masuk akal").
fn flip_digit(value: i64, rng: &mut SimpleRng) -> i64 {
    let s = value.abs().to_string();
    if s.len() < 2 {
        return value;
    }
    let idx = rng.next_usize(s.len() - 1);
    let mut bytes: Vec<u8> = s.into_bytes();
    let digit = bytes[idx];
    let replacement = if digit == b'9' { b'8' } else { digit + 1 };
    bytes[idx] = replacement;
    let parsed: i64 = String::from_utf8_lossy(&bytes).parse().unwrap_or(value);
    if value < 0 {
        -parsed
    } else {
        parsed
    }
}

/// RNG deterministik kecil (xorshift) — cukup untuk mengacak fixture, tanpa dependensi.
struct SimpleRng(u64);

impl SimpleRng {
    fn new(seed: u64) -> Self {
        SimpleRng(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn chance(&mut self, p: f64) -> bool {
        if p <= 0.0 {
            return false;
        }
        if p >= 1.0 {
            return true;
        }
        let r = (self.next_u64() % 10_000) as f64 / 10_000.0;
        r < p
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
TOTAL Rp 2.519.700
Syarat Pembayaran : 30 hari setelah invoice";

    #[tokio::test]
    async fn heuristik_mengambil_header() {
        let out = MockProvider::deterministic().extract(SAMPLE).await.unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert_eq!(v["po_number"], "PO/2026/00123");
        assert_eq!(v["po_date"], "2026-11-20");
        assert_eq!(v["supplier"]["name"], "PT Sinar Abadi Teknik");
        assert_eq!(v["supplier"]["npwp"], "01.234.567.8-012.000");
        assert_eq!(v["currency"], "IDR");
        assert_eq!(out.provider, "mock");
    }

    #[tokio::test]
    async fn heuristik_mengambil_dua_item() {
        let out = MockProvider::deterministic().extract(SAMPLE).await.unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        let items = v["items"].as_array().unwrap();
        assert_eq!(items.len(), 2, "items: {items:#?}");
        assert_eq!(items[0]["qty"], 100.0);
        assert_eq!(items[0]["unit"], "meter");
        assert_eq!(items[0]["unit_price"], 12500);
        assert_eq!(items[0]["line_total"], 1250000);
        assert_eq!(items[1]["unit_price"], 85000);
    }

    #[tokio::test]
    async fn heuristik_mengambil_ringkasan() {
        let out = MockProvider::deterministic().extract(SAMPLE).await.unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert_eq!(v["subtotal"], 2270000);
        assert_eq!(v["tax_amount"], 249700);
        assert_eq!(v["total_amount"], 2519700);
    }

    #[tokio::test]
    async fn hasil_heuristik_lolos_validasi_v1_sampai_v7() {
        // Ini klaim penting: baseline sederhana pun menghasilkan JSON yang secara
        // aritmatika konsisten, sehingga kegagalan yang terlihat di evaluasi benar-benar
        // berasal dari ekstraksi, bukan dari bug format.
        let out = MockProvider::deterministic().extract(SAMPLE).await.unwrap();
        let raw: po_core::RawExtraction = po_core::schema::parse_llm_json(&out.raw).unwrap();
        let po = raw.normalize();

        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let findings = po_core::validate::validate(&po, &po_core::ValidationContext::new(today));
        let kritis: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == po_core::validate::Severity::Critical)
            .collect();
        assert!(kritis.is_empty(), "temuan kritis: {kritis:#?}");
    }

    #[tokio::test]
    async fn heuristik_membaca_prioritas_mendesak() {
        let teks = "\
*** SEGERA - PRIORITAS TINGGI ***
PURCHASE ORDER
No. PO : PO/2026/00123
Prioritas : SEGERA (mendesak)
TOTAL Rp 2.519.700";
        let out = MockProvider::deterministic().extract(teks).await.unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert_eq!(v["priority"], "urgent");
    }

    #[tokio::test]
    async fn heuristik_tidak_menebak_normal_tanpa_label() {
        // SAMPLE (di atas) tidak memuat baris Prioritas: baseline harus menjawab null,
        // dan nilainya menjadi `Normal` hanya setelah normalisasi.
        let out = MockProvider::deterministic().extract(SAMPLE).await.unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert!(v["priority"].is_null(), "priority = {}", v["priority"]);
    }

    #[test]
    fn satuan_roll_dan_jerigen_tidak_melewatkan_baris() {
        // Regresi: "13 roll" dan "5 jerigen" dulu tidak dikenali sebagai satuan, sehingga
        // barisnya hilang dari hasil. Efeknya bukan galat, melainkan item yang lenyap —
        // sulit terlihat kecuali dengan membandingkan jumlah item per dokumen.
        let teks = "\
No Deskripsi Qty Satuan Harga Satuan Jumlah
1 Kabel NYA 1x2.5 mm 13 roll 381.000 4.953.000
2 Sabun Cuci Tangan 5L 5 jerigen 87.000 435.000";
        let items = heuristic_items(teks);
        assert_eq!(items.len(), 2, "items: {items:#?}");
        assert_eq!(items[0]["unit"], "roll");
        assert_eq!(items[1]["unit"], "jerigen");
        assert_eq!(items[1]["line_total"], 435000);
    }

    #[test]
    fn label_total_tidak_menangkap_subtotal() {
        // Bug yang tertangkap pratinjau evaluasi: `"total"` cocok dengan `"Subtotal"`.
        let text = "Subtotal 2.270.000\nPPN 11% 249.700\nTOTAL Rp 2.519.700";
        assert_eq!(
            labeled_amount(text, &["total", "grand total"]),
            Some(2_519_700)
        );
        assert_eq!(labeled_amount(text, &["subtotal"]), Some(2_270_000));
    }

    #[test]
    fn persentase_tidak_dibaca_sebagai_nominal() {
        // Bug kedua: "PPN 11% 249.700" → 11 terbaca sebagai nominal.
        let text = "PPN 11% 249.700";
        assert_eq!(labeled_amount(text, &["ppn", "vat"]), Some(249_700));

        let text2 = "PPN 12% (DPP Nilai Lain) 110.000";
        assert_eq!(labeled_amount(text2, &["ppn"]), Some(110_000));
    }

    #[test]
    fn pemisahan_label_dan_nilai() {
        assert_eq!(
            split_label_value("No. PO : PO/2026/00123"),
            Some(("No. PO".to_string(), "PO/2026/00123".to_string()))
        );
        assert_eq!(
            split_label_value("TOTAL Rp 2.519.700"),
            Some(("TOTAL".to_string(), "Rp 2.519.700".to_string()))
        );
        assert_eq!(
            split_label_value("Subtotal 2.270.000"),
            Some(("Subtotal".to_string(), "2.270.000".to_string()))
        );
        // baris tanpa nilai
        assert_eq!(split_label_value("PURCHASE ORDER"), None);
        assert_eq!(split_label_value(""), None);
    }

    #[tokio::test]
    async fn teks_tanpa_pola_menghasilkan_null_bukan_karangan() {
        let out = MockProvider::deterministic()
            .extract("dokumen ini tidak berisi pola PO sama sekali")
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert!(v["po_number"].is_null());
        assert!(v["items"].as_array().unwrap().is_empty());
        assert!(v["total_amount"].is_null());
    }

    #[test]
    fn rng_deterministik_untuk_seed_sama() {
        let mut a = SimpleRng::new(42);
        let mut b = SimpleRng::new(42);
        for _ in 0..20 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn flip_digit_mengubah_tepat_satu_digit() {
        let mut rng = SimpleRng::new(7);
        let original = 2_270_000i64;
        let changed = flip_digit(original, &mut rng);
        assert_ne!(changed, original);
        // jumlah digit tetap sama
        assert_eq!(changed.to_string().len(), original.to_string().len());
    }

    #[tokio::test]
    async fn fixture_doc_membaca_folder_tanpa_menebak_dari_teks() {
        // E6b sempat menghasilkan 0 dokumen karena mode fixture mencari folder dokumen
        // lewat teks OCR yang tidak memuat id maupun nomor PO. `with_fixture_doc` menerima
        // folder yang sudah diketahui, sehingga teks apa pun tetap terpetakan.
        let dir = std::env::temp_dir().join(format!("po-fixture-uji-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("expected.json"),
            r#"{"po_number":"PO/2026/00001","po_date":"2026-11-01",
                "subtotal":1000,"tax_amount":110,"total_amount":1110,
                "items":[{"line_no":1,"unit_price":1000,"unit":"pcs"}]}"#,
        )
        .unwrap();

        let p = MockProvider::with_fixture_doc(&dir, Perturbation::none());
        let out = p
            .extract("teks yang sama sekali tidak memuat nomor PO")
            .await
            .expect("folder diketahui, teks tidak perlu ditebak");
        let v: Value = serde_json::from_str(&out.raw).unwrap();
        assert_eq!(v["po_number"], "PO/2026/00001");
        assert_eq!(out.model, "fixture-perturbed");

        // Folder tanpa `expected.json` harus menjadi galat yang menyebut foldernya —
        // bukan galat yang menyalahkan teks.
        let kosong = dir.join("tanpa-gt");
        std::fs::create_dir_all(&kosong).unwrap();
        let err = MockProvider::with_fixture_doc(&kosong, Perturbation::none())
            .extract("apa pun")
            .await
            .unwrap_err();
        assert!(format!("{err}").contains("expected.json"), "dapat: {err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn perturbation_none_tidak_merusak() {
        let gt = json!({
            "po_number": "PO/2026/00001",
            "items": [{"line_no": 1, "unit_price": 1000, "unit": "pcs"}],
        });
        let out = perturb(gt.clone(), Perturbation::none(), Path::new("/tmp/PO-0001"));
        assert_eq!(out["po_number"], "PO/2026/00001");
        assert_eq!(out["items"][0]["unit"], "pcs");
    }

    #[test]
    fn perturbasi_deterministik_per_dokumen() {
        let gt = json!({
            "po_number": "PO/2026/00001",
            "subtotal": 1000, "tax_amount": 110, "total_amount": 1110,
            "items": [{"line_no": 1, "unit_price": 1000, "unit": "pcs"}],
        });
        let a = perturb(gt.clone(), Perturbation::default(), Path::new("/x/PO-0001"));
        let b = perturb(gt.clone(), Perturbation::default(), Path::new("/x/PO-0001"));
        let c = perturb(gt.clone(), Perturbation::default(), Path::new("/x/PO-0002"));
        assert_eq!(a, b, "dokumen sama harus menghasilkan keluaran sama");
        // dokumen berbeda hampir pasti berbeda (tidak dijamin, tapi sangat mungkin).
        // `gt` masih dipakai di sini, jadi `clone()` di atas wajib — versi sebelumnya
        // memindahkan `gt` ke `perturb` lalu memakainya lagi (build gagal).
        assert!(a != c || a == gt);
    }
}
