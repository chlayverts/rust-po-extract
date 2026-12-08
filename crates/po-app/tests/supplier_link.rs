//! Uji regresi: PO hasil ekstraksi harus tertaut ke supplier di master data.
//!
//! ## Gejala yang diuji
//!
//! Tangkapan layar BAB 4 (`docs/bab5/gambar/bab4/web-audit.png`) menampilkan
//! **Pemasok: "belum dikenali"**, padahal dokumen sumbernya memuat
//! `CV Mitra Listrik Nusantara` dan supplier itu **ada** di `db/seed.sql` dengan NPWP
//! yang sama. Akibatnya:
//!
//! - halaman detail & dasbor menampilkan "—" untuk pemasok;
//! - laporan yang mengelompokkan pembelian per vendor tidak mungkin dibuat;
//! - aturan V8 (duplikat nomor PO) tetap jalan, tetapi tidak ada cara mengetahui PO itu
//!   milik vendor yang sama dengan PO sebelumnya.
//!
//! ## Kenapa terpisah dari `tests/e2e_web.rs`
//!
//! Berkas ini sengaja kecil dan fokus pada satu jalur: `run_job` → apakah `supplier_id`
//! terisi. Bila nanti `run_job` berubah bentuk, kegagalan terbaca langsung sebagai
//! "supplier tidak tertaut", bukan sebagai kegagalan di tengah uji alur penuh.
//!
//! Jalankan: `cargo test -p po-app --test supplier_link`

use std::path::Path;

/// PDF satu halaman berisi teks PO, ditulis langsung sebagai byte (tanpa dependency).
///
/// Isinya sengaja memakai nama supplier yang **sama** dengan master data supaya
/// kegagalan tidak bisa disalahkan pada "namanya tidak mirip".
fn pdf_po() -> Vec<u8> {
    let lines = [
        "PURCHASE ORDER",
        "No PO: PO/2026/07701",
        "Tanggal: 20 November 2026",
        "Kepada: CV Mitra Listrik Nusantara",
        "NPWP: 02.345.678.9-013.000",
        "Subtotal: 1.250.000",
        "PPN: 137.500",
        "Total: 1.387.500",
    ];
    let mut content = String::from("BT /F1 12 Tf 40 780 Td 16 TL\n");
    for l in lines {
        content.push_str(&format!("({l}) Tj T*\n"));
    }
    content.push_str("ET");

    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            content
        ),
    ];

    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, body));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objs.len() + 1
    ));
    for off in &offsets {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        objs.len() + 1,
        xref
    ));
    out.into_bytes()
}

/// Siapkan database sementara + master data supplier (meniru `db/seed.sql`).
///
/// Seed sengaja **tidak** dibaca dari berkas: uji ini harus tetap bermakna bila isi
/// `db/seed.sql` diubah (mis. ditambah supplier lain). Yang penting di sini: master data
/// berisi supplier yang persis sama dengan dokumen uji.
async fn siapkan(dir: &Path) -> (sqlx::SqlitePool, std::path::PathBuf) {
    let url = format!("sqlite://{}", dir.join("uji.db").display());
    let pool = po_db::connect(&url).await.expect("koneksi sqlite");
    po_db::run_migrations(&pool).await.expect("migrasi");

    sqlx::query(
        "INSERT INTO suppliers (name, name_norm, npwp, status)
         VALUES ('CV Mitra Listrik Nusantara', 'mitra listrik nusantara',
                 '02.345.678.9-013.000', 'verified')",
    )
    .execute(&pool)
    .await
    .expect("master data supplier");

    let uploads = dir.join("uploads");
    std::fs::create_dir_all(&uploads).expect("folder unggahan");
    let berkas = uploads.join("po-uji.pdf");
    std::fs::write(&berkas, pdf_po()).expect("tulis PDF uji");
    (pool, berkas)
}

#[tokio::test]
async fn po_hasil_ekstraksi_tertaut_ke_supplier_yang_cocok() {
    let dir = std::env::temp_dir().join(format!("po-supplier-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder uji");
    let (pool, berkas) = siapkan(&dir).await;

    let ocr = po_ocr::engine_from_config("mock", None).expect("OCR mock");
    let llm = po_llm::provider_from_config("mock", Some("uji"), po_llm::LlmOptions::default())
        .expect("LLM mock");

    // Galat pipeline **dicetak**, bukan hanya di-`expect`: anotasi CI memotong pesan
    // panjang, dan tanpa sebab yang spesifik satu-satunya cara mengetahuinya adalah
    // mengunduh log job — yang tidak selalu bisa dari sandbox.
    let hasil = match po_app::run_job(&pool, &berkas, &*ocr, &*llm, "v2").await {
        Ok(v) => v,
        Err(e) => panic!("pipeline gagal: {e:?}"),
    };

    let po_id = hasil
        .po_id
        .expect("PO harus tersimpan agar ada yang bisa ditinjau");

    // Inilah asersi inti. Sebelum perbaikan: `supplier_id` NULL → halaman menampilkan
    // "belum dikenali" meski vendornya ada di master data.
    let (supplier_id, nomor): (Option<i64>, String) =
        sqlx::query_as("SELECT supplier_id, po_number FROM purchase_orders WHERE id = ?1")
            .bind(po_id)
            .fetch_one(&pool)
            .await
            .expect("PO terbaca");
    assert_eq!(
        supplier_id,
        Some(1),
        "PO {nomor} harus tertaut ke supplier #1 (CV Mitra Listrik Nusantara), bukan NULL"
    );

    let (nama,): (String,) = sqlx::query_as("SELECT name FROM suppliers WHERE id = 1")
        .fetch_one(&pool)
        .await
        .expect("supplier terbaca");
    assert_eq!(nama, "CV Mitra Listrik Nusantara");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn supplier_baru_tidak_digabung_otomatis() {
    // Aturan keras dari `po_core::supplier_match`: dua vendor tidak boleh digabung tanpa
    // konfirmasi manusia. Nama yang jauh berbeda harus menghasilkan `supplier_id` NULL,
    // **bukan** dipaksa masuk ke supplier yang kebetulan paling mirip.
    let dir = std::env::temp_dir().join(format!("po-supplier-baru-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder uji");
    let (_pool, _) = siapkan(&dir).await;

    let kartu = po_core::supplier_match::SupplierCandidate {
        id: 1,
        name: "CV Mitra Listrik Nusantara".into(),
        name_norm: "mitra listrik nusantara".into(),
        npwp: Some("02.345.678.9-013.000".into()),
    };
    let hasil = po_core::supplier_match::match_supplier(
        Some("PT Baja Perkasa Mandiri"),
        None,
        std::slice::from_ref(&kartu),
        po_core::supplier_match::MatchConfig::default(),
    );
    assert_eq!(
        hasil,
        po_core::supplier_match::MatchOutcome::None,
        "vendor yang jelas berbeda tidak boleh otomatis dipasangkan"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
