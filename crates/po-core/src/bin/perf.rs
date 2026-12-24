//! Harness kinerja **inti domain** — p50/p95/p99, tanpa I/O, tanpa jaringan.
//!
//! Kenapa ini ada. Semua uji lain di repo ini menjawab "benarkah hasilnya?"; tidak ada yang
//! menjawab "berapa lama, dan apakah angkanya memburuk?" Padahal dua hal itu berbeda: kode
//! yang benar tapi sepuluh kali lebih lambat tetap akan dirasakan pengguna, dan tanpa angka
//! tidak ada cara mengetahui kapan kemundurannya terjadi.
//!
//! **Apa yang diukur** (dan apa yang tidak):
//!
//! | Diukur | Tidak diukur |
//! |---|---|
//! | deserialisasi JSON hasil LLM (termasuk deserializer lenient) | panggilan LLM itu sendiri |
//! | normalisasi `RawExtraction` → `NormalizedPo` | OCR/Tesseract |
//! | validasi aturan V1–V8 | tulis/baca SQLite |
//! | skoring kepercayaan per field | render halaman web |
//!
//! Bagian yang diukur adalah bagian yang **milik kita**: sisanya adalah biaya pihak ketiga
//! (model bahasa, Tesseract, filesystem) yang tidak bisa diperbaiki dari sini dan angkanya
//! akan menyesatkan bila dicampur.
//!
//! ```text
//! cargo run --release -p po-core --bin perf -- --iterasi 2000
//! cargo run --release -p po-core --bin perf -- --item 40 --json /tmp/perf.json
//! ```
//!
//! Keluar dengan kode 1 bila p95 total melewati `--anggaran-p95-ms` (default 25 ms): satu
//! dokumen 40 item seharusnya selesai jauh di bawah itu, jadi batas ini hanya menangkap
//! kemunduran besar (mis. alokasi di dalam loop) tanpa gagal karena runner CI sedang sibuk.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;
use std::time::Instant;

use po_core::validate::validate;
use po_core::{
    score_document_fields, BuyerRaw, ItemRaw, RawExtraction, RawSupplier, Thresholds,
    ValidationContext,
};

/// Argumen baris perintah yang dipakai harness ini.
struct Args {
    iterasi: usize,
    item: usize,
    budget_p95_ms: f64,
    keluar_json: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        iterasi: 500,
        item: 40,
        budget_p95_ms: 25.0,
        keluar_json: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let Some(nilai) = it.next() else {
            return Err(format!("{flag} butuh nilai"));
        };
        match flag.as_str() {
            "--iterasi" => args.iterasi = nilai.parse().map_err(|_| "--iterasi bukan angka")?,
            "--item" => args.item = nilai.parse().map_err(|_| "--item bukan angka")?,
            "--anggaran-p95-ms" => {
                args.budget_p95_ms = nilai.parse().map_err(|_| "--anggaran-p95-ms bukan angka")?;
            }
            "--json" => args.keluar_json = Some(nilai),
            _ => return Err(format!("argumen tidak dikenal: {flag}")),
        }
    }
    if args.iterasi == 0 {
        return Err("--iterasi minimal 1".into());
    }
    if args.item == 0 {
        return Err("--item minimal 1".into());
    }
    Ok(args)
}

/// Dokumen contoh yang menyerupai PO sungguhan: nomor ber-pemisah, tanggal Indonesia,
/// NPWP 15 digit, dan `item` baris dengan nilai yang konsisten secara aritmatika.
fn dokumen(item: usize) -> RawExtraction {
    let items: Vec<ItemRaw> = (0..item)
        .map(|i| {
            let qty = (i % 5 + 1) as f64;
            let harga = 125_000_i64 * (i as i64 % 7 + 1);
            ItemRaw {
                line_no: Some(i as u32 + 1),
                description: Some(format!("Kertas HVS A4 80 gsm — kemasan {}", i + 1)),
                qty: Some(qty),
                unit: Some("rim".to_string()),
                unit_price: Some(harga),
                line_total: Some((qty as i64) * harga),
            }
        })
        .collect();
    let subtotal: i64 = items.iter().filter_map(|i| i.line_total).sum();

    RawExtraction {
        po_number: Some("PO/2026/XI/0001".to_string()),
        po_date: Some("20 November 2026".to_string()),
        supplier: Some(RawSupplier {
            name: Some("PT Sumber Makmur Sejahtera".to_string()),
            npwp: Some("01.234.567.8-901.000".to_string()),
            address: Some("Jl. Sudirman No. 1, Jakarta".to_string()),
            email: Some("penjualan@sumbermakmur.co.id".to_string()),
            phone: Some("021-555-0101".to_string()),
        }),
        buyer: Some(BuyerRaw {
            name: Some("Dinas Pendidikan Provinsi DKI Jakarta".to_string()),
            ..Default::default()
        }),
        items,
        subtotal: Some(subtotal),
        tax_rate: Some(11.0),
        tax_amount: Some(subtotal / 100 * 11),
        shipping: Some(150_000),
        discount: Some(0),
        total_amount: Some(subtotal + subtotal / 100 * 11 + 150_000),
        currency: Some("IDR".to_string()),
        payment_terms: Some("NET 30".to_string()),
        delivery_date: Some("30 November 2026".to_string()),
        notes: Some("Barang dikirim ke gudang lantai 2.".to_string()),
        priority: Some("normal".to_string()),
    }
}

/// p50/p95/p99 dari daftar durasi (ms). Dihitung dari salinan terurut.
fn persentil(terurut: &[f64], p: f64) -> f64 {
    if terurut.is_empty() {
        return 0.0;
    }
    let posisi = ((terurut.len() as f64 - 1.0) * p).round() as usize;
    terurut[posisi.min(terurut.len() - 1)]
}

/// Ringkasan statistik satu tahap.
struct Ringkas {
    p50: f64,
    p95: f64,
    p99: f64,
    rerata: f64,
    maks: f64,
}

impl Ringkas {
    fn dari(mut durasi: Vec<f64>) -> Self {
        durasi.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let jumlah: f64 = durasi.iter().sum();
        Ringkas {
            p50: persentil(&durasi, 0.50),
            p95: persentil(&durasi, 0.95),
            p99: persentil(&durasi, 0.99),
            rerata: jumlah / durasi.len() as f64,
            maks: durasi.last().copied().unwrap_or(0.0),
        }
    }

    fn json(&self) -> String {
        format!(
            "{{\"p50\":{:.4},\"p95\":{:.4},\"p99\":{:.4},\"rerata\":{:.4},\"maks\":{:.4}}}",
            self.p50, self.p95, self.p99, self.rerata, self.maks
        )
    }
}

/// Baris judul tabel. Angka diratakan ke kanan selebar 9 karakter supaya kolom lurus.
///
/// Nama kolom dirangkai dulu menjadi satu string, bukan diberikan sebagai empat argumen
/// `println!`: `rustfmt` memecah makro yang argumennya melebihi `fn_call_width`, dan bentuk
/// hasil pecahannya berbeda-beda menurut panjang. Satu argumen = satu bentuk, selamanya.
fn judul_tabel() {
    let kolom: String = ["p50 ms", "p95 ms", "p99 ms", "maks ms"]
        .map(|k| format!("{k:>9}"))
        .join(" ");
    println!("  {:<18} {kolom}", "tahap");
}

/// Satu baris tabel: nama tahap + empat persentil.
fn baris_tabel(nama: &str, r: &Ringkas) {
    let kolom: String = [r.p50, r.p95, r.p99, r.maks]
        .map(|v| format!("{v:>9.4}"))
        .join(" ");
    println!("  {nama:<18} {kolom}");
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("✘ {e}");
            return ExitCode::from(2);
        }
    };

    let contoh = dokumen(args.item);
    let json_contoh = match serde_json::to_string(&contoh) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("✘ gagal menserialkan dokumen contoh: {e}");
            return ExitCode::from(2);
        }
    };
    let ukuran_json = json_contoh.len();
    let ctx = ValidationContext::new(
        chrono::NaiveDate::from_ymd_opt(2026, 11, 25).expect("tanggal acuan valid"),
    );

    let mut deserialisasi = Vec::with_capacity(args.iterasi);
    let mut normalisasi = Vec::with_capacity(args.iterasi);
    let mut validasi = Vec::with_capacity(args.iterasi);
    let mut skoring = Vec::with_capacity(args.iterasi);
    let mut total = Vec::with_capacity(args.iterasi);

    // Satu putaran pemanasan: halaman pertama sering membayar biaya lazy-init allocator
    // dan cache instruksi, dan memasukkan biaya itu ke p95 membuat angka tidak stabil.
    {
        if let Ok(raw) = serde_json::from_str::<RawExtraction>(&json_contoh) {
            let po = raw.normalize();
            let finding = validate(&po, &ctx);
            let _ = score_document_fields(&po, &finding, Some(0.9_f32), Thresholds::default());
        }
    }

    for _ in 0..args.iterasi {
        let awal = Instant::now();

        let t0 = Instant::now();
        let raw: RawExtraction = match serde_json::from_str(&json_contoh) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("✘ deserialisasi gagal: {e}");
                return ExitCode::from(1);
            }
        };
        let d0 = t0.elapsed();

        let t1 = Instant::now();
        let po = raw.normalize();
        let d1 = t1.elapsed();

        let t2 = Instant::now();
        let finding = validate(&po, &ctx);
        let d2 = t2.elapsed();

        let t3 = Instant::now();
        let skor = score_document_fields(&po, &finding, Some(0.9_f32), Thresholds::default());
        let d3 = t3.elapsed();

        // Dipakai agar perhitungan tidak dioptimalkan keluar oleh kompilator.
        std::hint::black_box((skor.len(), skor.first().map(|(_, v)| v.score)));

        deserialisasi.push(d0.as_secs_f64() * 1000.0);
        normalisasi.push(d1.as_secs_f64() * 1000.0);
        validasi.push(d2.as_secs_f64() * 1000.0);
        skoring.push(d3.as_secs_f64() * 1000.0);
        total.push(awal.elapsed().as_secs_f64() * 1000.0);
    }

    let tahap: BTreeMap<&str, Ringkas> = BTreeMap::from([
        ("deserialisasi", Ringkas::dari(deserialisasi)),
        ("normalisasi", Ringkas::dari(normalisasi)),
        ("validasi V1-V8", Ringkas::dari(validasi)),
        ("skoring", Ringkas::dari(skoring)),
    ]);
    let total = Ringkas::dari(total);

    println!("Kinerja inti domain po-core");
    println!(
        "  iterasi: {} · item/dokumen: {} · ukuran JSON contoh: {} byte",
        args.iterasi, args.item, ukuran_json
    );
    println!();
    judul_tabel();
    for (nama, r) in &tahap {
        baris_tabel(nama, r);
    }
    baris_tabel("TOTAL/dokumen", &total);
    println!();
    println!(
        "  anggaran p95: {:.2} ms · terukur: {:.4} ms",
        args.budget_p95_ms, total.p95
    );

    if let Some(path) = &args.keluar_json {
        let mut keluar = String::new();
        let _ = write!(
            keluar,
            "{{\"iterasi\":{},\"item\":{},\"ukuran_json\":{},\"anggaran_p95_ms\":{},\"tahap\":{{",
            args.iterasi, args.item, ukuran_json, args.budget_p95_ms
        );
        let mut pertama = true;
        for (nama, r) in &tahap {
            if !pertama {
                keluar.push(',');
            }
            pertama = false;
            let _ = write!(keluar, "\"{}\":{}", nama, r.json());
        }
        let _ = write!(keluar, "}},\"total\":{}}}", total.json());
        if let Err(e) = std::fs::write(path, keluar + "\n") {
            eprintln!("✘ gagal menulis {path}: {e}");
            return ExitCode::from(2);
        }
    }

    if total.p95 > args.budget_p95_ms {
        eprintln!(
            "✘ p95 {:.4} ms melewati anggaran {:.2} ms",
            total.p95, args.budget_p95_ms
        );
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    //! Uji untuk bagian yang **tidak** butuh waktu sungguhan: statistik dan dokumen contoh.
    //!
    //! Tanpa ini, seluruh berkas ini berkontribusi 0 % pada cakupan dan tidak ada yang
    //! memeriksa apakah persentil dihitung benar — angka kinerja yang salah akan tetap
    //! terlihat masuk akal.

    use super::*;

    #[test]
    fn persentil_pada_daftar_terurut() {
        let d = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(persentil(&d, 0.0), 1.0);
        assert_eq!(persentil(&d, 0.5), 3.0);
        assert_eq!(persentil(&d, 1.0), 5.0);
    }

    #[test]
    fn persentil_daftar_kosong_tidak_panic() {
        assert_eq!(persentil(&[], 0.5), 0.0);
    }

    #[test]
    fn persentil_satu_nilai() {
        assert_eq!(persentil(&[7.5], 0.95), 7.5);
    }

    #[test]
    fn ringkas_mengurutkan_sebelum_menghitung() {
        // Dimasukkan tidak berurutan: median harus tetap 2,0, bukan nilai tengah posisi.
        let r = Ringkas::dari(vec![3.0, 1.0, 2.0]);
        assert_eq!(r.p50, 2.0);
        assert_eq!(r.maks, 3.0);
        assert!((r.rerata - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn ringkas_json_berisi_lima_kunci() {
        let r = Ringkas::dari(vec![1.0, 2.0]);
        let j = r.json();
        for kunci in ["\"p50\"", "\"p95\"", "\"p99\"", "\"rerata\"", "\"maks\""] {
            assert!(j.contains(kunci), "kunci {kunci} hilang dari {j}");
        }
    }

    #[test]
    fn dokumen_contoh_konsisten_secara_aritmatika() {
        let d = dokumen(40);
        assert_eq!(d.items.len(), 40, "jumlah item harus sesuai permintaan");
        let jumlah_baris: i64 = d.items.iter().filter_map(|i| i.line_total).sum();
        assert_eq!(
            d.subtotal,
            Some(jumlah_baris),
            "subtotal harus sama dengan jumlah baris"
        );
        let subtotal = d.subtotal.expect("subtotal terisi");
        assert_eq!(d.tax_amount, Some(subtotal / 100 * 11));
        assert_eq!(
            d.total_amount,
            Some(subtotal + subtotal / 100 * 11 + d.shipping.unwrap_or(0))
        );
        assert!(
            d.items.iter().all(|i| i.line_total.is_some()),
            "setiap baris harus punya total"
        );
    }

    #[test]
    fn dokumen_contoh_bervariasi_antar_jumlah_item() {
        assert_eq!(dokumen(1).items.len(), 1);
        assert_eq!(dokumen(12).items.len(), 12);
    }
}
