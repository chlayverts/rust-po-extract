//! Bukti untuk klaim arsitektur — bukan alasan yang terdengar masuk akal.
//!
//! `docs/02` dan `docs/12` menyatakan: server web (`app`) dan worker (`extract-queue`)
//! membuka **file SQLite yang sama**, dan WAL + `busy_timeout` 10 detik membuat keduanya
//! bisa menulis tanpa saling menggagalkan. Sampai uji ini ada, klaim tersebut hanya
//! penalaran — tidak satu pun uji menyentuh dua penulis bersamaan.
//!
//! Dua *pool* di sini mewakili dua proses: SQLite mengunci di tingkat berkas, bukan
//! proses, sehingga perilakunya sama dengan `app` + `worker` yang berjalan terpisah.
//!
//! Yang dibuktikan:
//! 1. Penulisan bersamaan (autocommit) tidak memunculkan `SQLITE_BUSY` dan tidak
//!    menghilangkan baris.
//! 2. Transaksi tulis-wajar (`BEGIN` → beberapa `INSERT` → `COMMIT`) juga berjalan.
//! 3. Transaksi **baca-lalu-tulis** — bentuk `repo::create_job` — juga berjalan. Ini
//!    kasus yang paling mudah gagal: transaksi `DEFERRED` yang sudah membaca lalu ingin
//!    menulis harus naik dari snapshot baca ke kunci tulis, dan SQLite tidak menunggu
//!    selamanya untuk itu.
//! 4. Pembaca tidak terhalang penulis — alasan WAL dipilih.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn directory_uji(nama: &str) -> PathBuf {
    static NOMOR: AtomicUsize = AtomicUsize::new(0);
    let unik = NOMOR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "po-konkurensi-{}-{nama}-{unik}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder uji");
    dir
}

/// Database baru dengan skema lengkap. Dua pool dibuka di atasnya, seperti dua proses.
async fn dua_pool(nama: &str) -> (PathBuf, sqlx::SqlitePool, sqlx::SqlitePool) {
    let dir = directory_uji(nama);
    let url = format!("sqlite://{}", dir.join("app.db").display());
    let penyiap = po_db::connect(&url).await.expect("koneksi penyiapan");
    po_db::run_migrations(&penyiap).await.expect("migrasi");
    penyiap.close().await;

    let a = po_db::connect(&url).await.expect("pool pertama");
    let b = po_db::connect(&url).await.expect("pool kedua");
    (dir, a, b)
}

/// `SQLITE_BUSY` adalah galat yang masuk akal untuk uji ini; galat lain berarti ada yang
/// salah dengan koneksi atau skema, bukan dengan konkurensi.
fn hanya_busy(e: &sqlx::Error) -> bool {
    let pesan = e.to_string().to_lowercase();
    pesan.contains("database is locked") || pesan.contains("sqlite_busy")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn penulisan_autocommit_bersamaan_tidak_kehilangan_baris() {
    let (dir, a, b) = dua_pool("autocommit").await;
    const JUMLAH: i64 = 150;

    let kerja = |pool: sqlx::SqlitePool, penulis: &'static str| async move {
        let mut gagal = 0;
        for i in 0..JUMLAH {
            let hasil = sqlx::query(
                "INSERT INTO extraction_jobs (llm_provider, error_message) VALUES (?1, ?2)",
            )
            .bind(penulis)
            .bind(format!("baris {i}"))
            .execute(&pool)
            .await;
            if let Err(e) = hasil {
                assert!(hanya_busy(&e), "galat tak terduga dari {penulis}: {e}");
                gagal += 1;
            }
        }
        gagal
    };

    let (ga, gb) = tokio::join!(kerja(a.clone(), "a"), kerja(b.clone(), "b"));
    assert_eq!(
        ga + gb,
        0,
        "penulisan autocommit tidak boleh gagal karena kunci"
    );

    let (total,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM extraction_jobs")
        .fetch_one(&a)
        .await
        .expect("hitung baris");
    assert_eq!(
        total,
        2 * JUMLAH,
        "tidak boleh ada baris yang hilang saat dua penulis berjalan bersamaan"
    );

    a.close().await;
    b.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transaksi_tulis_bersamaan_tidak_saling_menggagalkan() {
    let (dir, a, b) = dua_pool("transaksi").await;
    const TRANSAKSI: i64 = 40;
    const BARIS_PER_TRANSAKSI: i64 = 5;

    let kerja = |pool: sqlx::SqlitePool, penulis: &'static str| async move {
        let mut gagal = 0;
        for t in 0..TRANSAKSI {
            let mut tx = match pool.begin().await {
                Ok(tx) => tx,
                Err(e) => {
                    assert!(hanya_busy(&e), "begin gagal: {e}");
                    gagal += 1;
                    continue;
                }
            };
            let mut rusak = false;
            for i in 0..BARIS_PER_TRANSAKSI {
                let hasil = sqlx::query(
                    "INSERT INTO extraction_jobs (llm_provider, error_message) VALUES (?1, ?2)",
                )
                .bind(penulis)
                .bind(format!("tx {t} baris {i}"))
                .execute(&mut *tx)
                .await;
                if let Err(e) = hasil {
                    assert!(hanya_busy(&e), "insert gagal: {e}");
                    rusak = true;
                    break;
                }
            }
            // Transaksi yang gagal di tengah harus dibatalkan utuh: tidak boleh ada
            // transaksi setengah jadi yang lolos, karena PO tanpa item tidak bisa diaudit.
            if rusak || tx.commit().await.is_err() {
                gagal += 1;
            }
        }
        gagal
    };

    let (ga, gb) = tokio::join!(kerja(a.clone(), "a"), kerja(b.clone(), "b"));
    assert_eq!(
        ga + gb,
        0,
        "transaksi tulis tidak boleh saling menggagalkan"
    );

    let (total,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM extraction_jobs")
        .fetch_one(&a)
        .await
        .expect("hitung baris");
    let harapan = 2 * TRANSAKSI * BARIS_PER_TRANSAKSI;
    assert_eq!(
        total, harapan,
        "seluruh transaksi harus utuh, bukan sebagian"
    );

    a.close().await;
    b.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Bentuk `repo::create_job`: `BEGIN` → `SELECT` (cari lampiran dengan SHA sama) →
/// `INSERT`. Inilah pola yang paling rawan: transaksi `DEFERRED` yang sudah memegang
/// snapshot baca harus naik ke kunci tulis, dan SQLite menolak kenaikan itu dengan
/// `SQLITE_BUSY` seketika — `busy_timeout` tidak berlaku di titik itu.
///
/// Inilah temuan uji ini pada versi pertama: **41 dari 80 transaksi gagal** dengan
/// `database is locked` saat `app` dan `worker` menyimpan bersamaan. Perbaikannya
/// `po_db::transaksi_tulis` (`BEGIN IMMEDIATE`), dan uji ini memakai helper yang sama
/// dengan produksi — bukan salinan yang bisa menyimpang.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transaksi_baca_lalu_tulis_bersamaan_tetap_berhasil() {
    let (dir, a, b) = dua_pool("baca-tulis").await;
    const JUMLAH: i64 = 40;

    let kerja = |pool: sqlx::SqlitePool, penulis: &'static str| async move {
        let mut gagal = 0;
        for i in 0..JUMLAH {
            let mut tx = match po_db::transaksi_tulis(&pool).await {
                Ok(tx) => tx,
                Err(e) => {
                    assert!(
                        e.to_string().to_lowercase().contains("locked")
                            || e.to_string().to_lowercase().contains("busy"),
                        "begin gagal: {e}"
                    );
                    gagal += 1;
                    continue;
                }
            };
            let sha = format!("{penulis}-{i}");
            let ada: Result<Option<(i64,)>, sqlx::Error> = sqlx::query_as(
                "SELECT id FROM attachments WHERE sha256 = ?1 ORDER BY id ASC LIMIT 1",
            )
            .bind(&sha)
            .fetch_optional(&mut *tx)
            .await;
            let attachment_id = match ada {
                Ok(Some((id,))) => id,
                Ok(None) => {
                    let ins = sqlx::query(
                        "INSERT INTO attachments (file_path, file_name, mime_type, size_bytes, sha256)
                         VALUES (?1, ?2, 'application/pdf', 1, ?3)",
                    )
                    .bind(format!("{sha}.pdf"))
                    .bind(format!("{sha}.pdf"))
                    .bind(&sha)
                    .execute(&mut *tx)
                    .await;
                    match ins {
                        Ok(r) => r.last_insert_rowid(),
                        Err(e) => {
                            assert!(hanya_busy(&e), "insert lampiran gagal: {e}");
                            gagal += 1;
                            continue;
                        }
                    }
                }
                Err(e) => {
                    assert!(hanya_busy(&e), "select gagal: {e}");
                    gagal += 1;
                    continue;
                }
            };
            let sebelum = sqlx::query(
                "INSERT INTO extraction_jobs (attachment_id, llm_provider) VALUES (?1, ?2)",
            )
            .bind(attachment_id)
            .bind(penulis)
            .execute(&mut *tx)
            .await
            .is_ok();
            if !sebelum || tx.commit().await.is_err() {
                gagal += 1;
            }
        }
        gagal
    };

    let (ga, gb) = tokio::join!(kerja(a.clone(), "a"), kerja(b.clone(), "b"));
    assert_eq!(
        ga + gb,
        0,
        "transaksi baca-lalu-tulis (pola `create_job`) tidak boleh gagal karena kunci"
    );

    let (jobs,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM extraction_jobs")
        .fetch_one(&a)
        .await
        .expect("hitung job");
    assert_eq!(
        jobs,
        2 * JUMLAH,
        "setiap transaksi harus menghasilkan satu job"
    );

    a.close().await;
    b.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pembaca tidak boleh terhalang penulis: itu alasan WAL dipilih.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pembaca_tetap_berjalan_saat_penulis_menulis() {
    let (dir, a, b) = dua_pool("pembaca").await;

    let penulis = {
        let pool = a.clone();
        async move {
            for i in 0..200 {
                sqlx::query("INSERT INTO extraction_jobs (llm_provider) VALUES (?1)")
                    .bind(format!("w{i}"))
                    .execute(&pool)
                    .await
                    .expect("penulisan tidak boleh gagal");
            }
        }
    };
    let pembaca = {
        let pool = b.clone();
        async move {
            let mut terbaca = 0;
            for _ in 0..200 {
                let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM extraction_jobs")
                    .fetch_one(&pool)
                    .await
                    .expect("pembacaan tidak boleh gagal saat ada penulis");
                // Hitungan boleh berubah selama pembacaan (memang itu intinya), tetapi
                // tidak boleh pernah turun: tidak ada penghapusan di uji ini.
                assert!(n >= terbaca, "jumlah baris tidak boleh mundur");
                terbaca = n;
            }
        }
    };

    tokio::join!(penulis, pembaca);

    a.close().await;
    b.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}
