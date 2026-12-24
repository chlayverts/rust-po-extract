//! Uji terhadap **Redis sungguhan**, bukan server palsu.
//!
//! `web::pembatas_login` punya uji unit dengan server Redis palsu: protokolnya dikirim dan
//! dibaca byte demi byte, dan itu membuktikan klien ini berbicara RESP dengan benar. Yang
//! **tidak** dapat dibuktikan server palsu adalah perilaku Redis sendiri: apakah `INCR`
//! benar-benar menaikkan hitungan yang sama dari dua proses, apakah `PEXPIRE` benar-benar
//! membuat kuncinya hilang, dan apakah jawaban asli (bukan tiruan) terbaca klien ini.
//!
//! Uji di berkas ini hanya berjalan bila `PO_TEST_REDIS_URL` disetel; di CI job `build +
//! test` menyediakan layanan `redis:7-alpine`. Tanpa variabel itu, uji **melewati diri
//! sendiri** dengan pesan yang jelas — bukan lulus diam-diam, dan bukan gagal karena
//! lingkungan tidak lengkap (pola yang sama dengan uji Tesseract).

use std::time::Duration;

use po_app::web::pembatas_login::Pembatas;

/// URL Redis dari lingkungan, bila ada.
fn url_redis() -> Option<String> {
    std::env::var("PO_TEST_REDIS_URL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Kunci unik per uji, supaya sisa uji sebelumnya (TTL 15 menit) tidak memengaruhi uji ini.
fn kunci_unik(nama: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NOMOR: AtomicUsize = AtomicUsize::new(0);
    let unik = NOMOR.fetch_add(1, Ordering::Relaxed);
    format!("uji-{nama}-{}-{unik}", std::process::id())
}

#[tokio::test]
async fn dua_instance_berbagi_hitungan_di_redis_sungguhan() {
    let Some(url) = url_redis() else {
        eprintln!("dilewati: PO_TEST_REDIS_URL tidak disetel (lihat ci.yml, layanan `redis`)");
        return;
    };
    let jendela = Duration::from_secs(60);
    let a = Pembatas::redis(&url, "ip_akun", jendela, 2).expect("url Redis sah");
    let b = Pembatas::redis(&url, "ip_akun", jendela, 2).expect("url Redis sah");
    let kunci = kunci_unik("bagi");

    assert_eq!(a.mode(), "redis");
    assert!(!a.catat_gagal(&kunci).await);
    assert!(!b.catat_gagal(&kunci).await);
    assert!(
        a.catat_gagal(&kunci).await,
        "instance A harus melihat hitungan milik instance B"
    );
    assert!(
        b.diblokir(&kunci).await,
        "B juga harus melihat blokir yang sama"
    );
    assert_eq!(a.galat_redis(), 0, "tidak boleh ada galat: Redis tersedia");

    // Login berhasil → catatan hilang untuk **kedua** instance.
    a.lupakan(&kunci).await;
    assert!(!b.diblokir(&kunci).await);
}

#[tokio::test]
async fn kedaluwarsa_benar_benar_bekerja_di_redis_sungguhan() {
    let Some(url) = url_redis() else {
        eprintln!("dilewati: PO_TEST_REDIS_URL tidak disetel (lihat ci.yml, layanan `redis`)");
        return;
    };
    // Jendela 2 detik: cukup pendek untuk diuji, cukup panjang agar `PEXPIRE` sempat dijalankan.
    let p = Pembatas::redis(&url, "ip", Duration::from_secs(2), 1).expect("url Redis sah");
    let kunci = kunci_unik("ttl");

    assert!(!p.catat_gagal(&kunci).await);
    assert!(
        p.catat_gagal(&kunci).await,
        "batas 1: kegagalan kedua memblokir"
    );
    assert!(p.diblokir(&kunci).await);

    // Server palsu tidak pernah benar-benar menghapus kunci; Redis sungguhan melakukannya
    // lewat PEXPIRE. Inilah yang membuktikan TTL-nya dipasang, bukan hanya dikirim.
    tokio::time::sleep(Duration::from_millis(2_600)).await;
    assert!(
        !p.diblokir(&kunci).await,
        "setelah jendela 2 detik lewat, kunci harus kedaluwarsa sendiri"
    );
    assert_eq!(p.galat_redis(), 0);
}

#[tokio::test]
async fn galat_redis_tetap_menghasilkan_pembatas_yang_bekerja() {
    // Alamat yang tidak ada yang mendengarkan: sengaja **tidak** memakai layanan CI, agar
    // jalur "Redis tidak dapat dipakai" juga dieksekusi di lingkungan sungguhan (bukan
    // hanya di uji unit yang memakai port tertutup di mesin yang sama).
    let p = Pembatas::redis("redis://127.0.0.1:1", "ip", Duration::from_secs(60), 1)
        .expect("url sah walau servernya tidak ada");
    let kunci = kunci_unik("mati");
    assert!(!p.catat_gagal(&kunci).await);
    assert!(
        p.catat_gagal(&kunci).await,
        "cadangan memori harus tetap berlaku"
    );
    assert!(
        p.galat_redis() >= 2,
        "setiap galat harus terlihat di /metrics"
    );
}
