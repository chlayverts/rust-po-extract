//! Pembatas percobaan login yang dapat dipakai **lebih dari satu proses**.
//!
//! `LoginLimiter` menyimpan catatan di memori proses. Itu cukup untuk `po-app serve`
//! (satu proses), tetapi salah dalam dua keadaan yang nyata: menjalankan dua replika
//! (batas efektif menjadi dua kali lipat, dan menyerang replika bergiliran menghindari
//! blokir) dan menjalankan ulang container (hitungan hilang, jadi penyerang cukup
//! menunggu deploy). Modul ini menambahkan backend Redis untuk kedua keadaan itu.
//!
//! # Kenapa klien Redis ditulis sendiri
//!
//! Kebutuhannya tiga perintah: `INCR`, `PEXPIRE`, `DEL` (plus `GET`/`PTTL` untuk membaca
//! dan memperbaiki keadaan). Menambah `redis` + `connection-manager` berarti menarik
//! belasan crate ke lockfile akademik ini, semuanya harus melewati `cargo-deny` dan
//! audit RUSTSEC — untuk sesuatu yang protokolnya bisa diuji dengan server palsu di
//! dalam uji unit. Yang **tidak** didukung juga dinyatakan terang: `rediss://` (TLS)
//! ditolak dengan pesan, bukan diam-diam menyambung tanpa enkripsi.
//!
//! # Jendela waktu
//!
//! Memori memakai jendela **geser** (10 kegagalan dalam 15 menit terakhir). Redis di
//! sini memakai jendela **tetap** per kunci: `INCR` lalu `PEXPIRE` pada hitungan
//! pertama. Konsekuensinya jujur: penyerang yang menembak tepat di batas jendela bisa
//! mendapat hingga dua kali batas. Untuk tujuan (memperlambat penebakan kata sandi,
//! bukan menegakkan kuota presisi) itu diterima, dan lebih penting: perilakunya dapat
//! dibuktikan dengan server palsu, bukan diklaim lewat skrip Lua yang tidak diuji.
//!
//! # Saat Redis mati
//!
//! Setiap galat (koneksi ditolak, batas waktu 300 ms, jawaban tak terbaca) membuat
//! pembatas **jatuh ke catatan memori proses** dan menaikkan penghitung
//! `po_login_pembatas_galat_total` di `/metrics`. Memilih "buka saja" akan membuat
//! gangguan Redis menjadi cara mematikan perlindungan login; memilih "tolak semua"
//! akan mengunci kantor karena satu layanan tambahan mati.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use super::handlers::auth::LoginLimiter;

/// Batas waktu satu perintah Redis.
///
/// Lebih lama dari ini, pengguna menunggu di halaman login — dan antrean request HTTP
/// ikut tertahan. 300 ms jauh di atas latensi Redis normal (sub-milidetik di host yang
/// sama) dan cukup pendek untuk tidak terasa.
const BATAS_WAKTU: Duration = Duration::from_millis(300);

/// Galat Redis, dengan pesan yang menyebut apa yang gagal.
#[derive(Debug, Clone)]
pub struct GalatRedis(pub String);

impl GalatRedis {
    fn baru(pesan: impl Into<String>) -> Self {
        GalatRedis(pesan.into())
    }
}

impl std::fmt::Display for GalatRedis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GalatRedis {}

type Hasil<T> = Result<T, GalatRedis>;

// --------------------------------------------------------------- url & resep kunci

/// Bagian-bagian `REDIS_URL` yang benar-benar dipakai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlamatRedis {
    pub host: String,
    pub port: u16,
    pub pengguna: Option<String>,
    pub sandi: Option<String>,
    pub db: Option<u32>,
}

impl AlamatRedis {
    fn alamat(&self) -> String {
        // IPv6 ditulis dengan kurung siku agar `host:port` tidak ambigu.
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Urai `redis://[[pengguna]:sandi@]host[:port][/db]`.
///
/// `rediss://` **ditolak** dengan pesan yang menyebut alasannya. Diam-diam menyambung
/// tanpa TLS ke alamat yang ditulis `rediss://` adalah jenis kebohongan yang mahal:
/// kata sandi Redis dan isi perintahnya akan lewat jaringan terbuka.
pub fn urai_url(url: &str) -> Hasil<AlamatRedis> {
    let sisa = url.trim();
    let sisa = match sisa.split_once("://") {
        Some((skema, sisa)) => {
            let skema = skema.to_ascii_lowercase();
            if skema == "rediss" {
                return Err(GalatRedis::baru(
                    "rediss:// (TLS) belum didukung klien ini; pakai redis:// di jaringan \
                     internal (docker compose: `redis://redis:6379`) atau tunnel SSH",
                ));
            }
            if skema != "redis" {
                return Err(GalatRedis::baru(format!(
                    "skema `{skema}` tidak dikenal; pakai redis://host:port"
                )));
            }
            sisa
        }
        None => sisa,
    };

    // Bagian akun dipisah pada '@' **terakhir**: sandi boleh memuat '@' yang ditulis
    // sebagai bagian URL-nya, tetapi '@' pemisah selalu yang terakhir.
    let (akun, sisa) = match sisa.rsplit_once('@') {
        Some((akun, sisa)) => (Some(akun), sisa),
        None => (None, sisa),
    };

    let (hostport, db) = match sisa.split_once('/') {
        Some((hp, db)) => {
            let db = if db.is_empty() {
                None
            } else {
                Some(db.parse::<u32>().map_err(|_| {
                    GalatRedis::baru(format!("nomor db `{db}` bukan angka pada REDIS_URL"))
                })?)
            };
            (hp, db)
        }
        None => (sisa, None),
    };

    let (pengguna, sandi) = match akun {
        None => (None, None),
        Some("") => (None, None),
        Some(a) => match a.split_once(':') {
            Some((u, p)) if !u.is_empty() => (Some(u.to_string()), Some(p.to_string())),
            Some((_, p)) => (None, Some(p.to_string())),
            None => (None, Some(a.to_string())),
        },
    };

    let (host, port) = if let Some(isi) = hostport.strip_prefix('[') {
        let (h, sisa) = isi
            .split_once(']')
            .ok_or_else(|| GalatRedis::baru("IPv6 pada REDIS_URL harus ditutup `]`"))?;
        let port = match sisa.strip_prefix(':') {
            Some(p) if !p.is_empty() => p
                .parse::<u16>()
                .map_err(|_| GalatRedis::baru(format!("port `{p}` bukan angka pada REDIS_URL")))?,
            Some(_) => return Err(GalatRedis::baru("port kosong setelah `:` pada REDIS_URL")),
            None => 6379,
        };
        (h.to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => {
                let port = p.parse::<u16>().map_err(|_| {
                    GalatRedis::baru(format!("port `{p}` bukan angka pada REDIS_URL"))
                })?;
                (h.to_string(), port)
            }
            None => (hostport.to_string(), 6379),
        }
    };

    if host.is_empty() {
        return Err(GalatRedis::baru("REDIS_URL tidak menyebut host"));
    }

    Ok(AlamatRedis {
        host,
        port,
        pengguna,
        sandi,
        db,
    })
}

/// Sidik jari FNV-1a 64-bit untuk kunci di Redis.
///
/// Kunci asli adalah `ip|email`, dan email datang dari permintaan — tanpa pemendekan, satu
/// permintaan dengan email 100 KB meninggalkan kunci 100 KB di Redis selama 15 menit.
/// Sidik jari membuat panjang kunci tetap 16 heksadesimal dan membuang karakter aneh.
///
/// Tabrakan hanya bisa **memperketat** satu klien (dua kunci berbagi hitungan), tidak pernah
/// melonggarkan, dan mencarinya hanya merugikan penyerang sendiri — jadi untuk pembatas
/// login ini cukup, tanpa menarik crate hash kriptografis.
fn sidik(kunci: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in kunci.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

// ------------------------------------------------------------------- klien RESP

/// Jawaban Redis yang dipahami klien ini.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Balasan {
    /// `+OK`
    Teks(String),
    /// `:123`
    Angka(i64),
    /// `$5\r\nhello` (atau `$-1` untuk nol)
    Data(Option<String>),
}

/// Klien Redis minimal (RESP2) di atas satu koneksi TCP.
///
/// Satu koneksi, bukan pool: laju percobaan login di aplikasi ini puluhan per menit,
/// sementara setiap galat menutup koneksi sehingga tidak pernah menumpuk keadaan rusak.
/// Yang dibayar adalah serialisasi perintah antar-request — dan itu jauh di bawah biaya
/// verifikasi kata sandi (`argon2`) yang sudah ada di jalur yang sama.
pub struct KlienRedis {
    alamat: AlamatRedis,
    koneksi: tokio::sync::Mutex<Option<BufReader<TcpStream>>>,
}

impl KlienRedis {
    pub fn baru(alamat: AlamatRedis) -> Self {
        KlienRedis {
            alamat,
            koneksi: tokio::sync::Mutex::new(None),
        }
    }

    /// Alamat yang dipakai, untuk pesan log (tanpa sandi).
    pub fn alamat_tampil(&self) -> String {
        self.alamat.alamat()
    }

    /// Kirim satu perintah dan kembalikan jawaban mentahnya.
    async fn perintah(&self, args: &[&str]) -> Hasil<Balasan> {
        let mut g = self.koneksi.lock().await;
        if g.is_none() {
            *g = Some(self.sambung().await?);
        }
        let batas = BATAS_WAKTU;
        let kerja = async {
            let aliran = g
                .as_mut()
                .ok_or_else(|| GalatRedis::baru("koneksi Redis hilang"))?;
            kirim(aliran, args).await?;
            terima(aliran).await
        };
        let hasil = match tokio::time::timeout(batas, kerja).await {
            Ok(hasil) => hasil,
            Err(_) => Err(GalatRedis::baru(format!(
                "Redis tidak menjawab dalam {} ms",
                batas.as_millis()
            ))),
        };
        if hasil.is_err() {
            // Koneksi dibuang, bukan dipakai ulang: setelah galat, jawaban yang tertinggal
            // di buffer akan terbaca sebagai jawaban perintah berikutnya.
            *g = None;
        }
        hasil
    }

    async fn perintah_angka(&self, args: &[&str]) -> Hasil<i64> {
        match self.perintah(args).await? {
            Balasan::Angka(n) => Ok(n),
            Balasan::Teks(t) => Ok(match t.as_str() {
                "OK" => 1,
                _ => 0,
            }),
            Balasan::Data(d) => d
                .and_then(|d| d.trim().parse::<i64>().ok())
                .ok_or_else(|| GalatRedis::baru("jawaban Redis bukan angka")),
        }
    }

    async fn sambung(&self) -> Hasil<BufReader<TcpStream>> {
        let kerja = async {
            let aliran = TcpStream::connect(self.alamat.alamat())
                .await
                .map_err(|e| {
                    GalatRedis::baru(format!(
                        "gagal menyambung ke Redis di {}: {e}",
                        self.alamat.alamat()
                    ))
                })?;
            let _ = aliran.set_nodelay(true);
            let mut r = BufReader::new(aliran);
            if let Some(sandi) = &self.alamat.sandi {
                let perintah: Vec<&str> = match &self.alamat.pengguna {
                    Some(u) => vec!["AUTH", u, sandi],
                    None => vec!["AUTH", sandi],
                };
                kirim(&mut r, &perintah)
                    .await
                    .map_err(|e| GalatRedis::baru(format!("AUTH tidak terkirim: {e}")))?;
                terima(&mut r)
                    .await
                    .map_err(|e| GalatRedis::baru(format!("AUTH ditolak: {e}")))?;
            }
            if let Some(db) = self.alamat.db {
                let db = db.to_string();
                kirim(&mut r, &["SELECT", &db]).await?;
                terima(&mut r)
                    .await
                    .map_err(|e| GalatRedis::baru(format!("SELECT {db} ditolak: {e}")))?;
            }
            Ok(r)
        };
        tokio::time::timeout(BATAS_WAKTU, kerja)
            .await
            .map_err(|_| GalatRedis::baru("menyambung ke Redis melebihi batas waktu"))?
    }
}

/// Tulis satu perintah dalam format RESP (*array of bulk strings*).
async fn kirim(r: &mut BufReader<TcpStream>, args: &[&str]) -> Hasil<()> {
    let mut pesan = Vec::with_capacity(64);
    pesan.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for a in args {
        pesan.extend_from_slice(format!("${}\r\n", a.len()).as_bytes());
        pesan.extend_from_slice(a.as_bytes());
        pesan.extend_from_slice(b"\r\n");
    }
    r.write_all(&pesan)
        .await
        .map_err(|e| GalatRedis::baru(format!("gagal menulis ke Redis: {e}")))?;
    r.flush()
        .await
        .map_err(|e| GalatRedis::baru(format!("gagal menulis ke Redis: {e}")))
}

/// Baca satu jawaban. Jawaban `-ERR ...` menjadi `Err`, bukan nilai.
async fn terima(r: &mut BufReader<TcpStream>) -> Hasil<Balasan> {
    let mut buf = String::new();
    let n = r
        .read_line(&mut buf)
        .await
        .map_err(|e| GalatRedis::baru(format!("gagal membaca dari Redis: {e}")))?;
    if n == 0 {
        return Err(GalatRedis::baru("Redis menutup koneksi"));
    }
    let baris = buf.trim_end_matches(['\r', '\n']);
    let (tanda, isi) = baris.split_at(1.min(baris.len()));
    match tanda {
        "+" => Ok(Balasan::Teks(isi.to_string())),
        "-" => Err(GalatRedis::baru(format!("Redis: {isi}"))),
        ":" => isi
            .parse::<i64>()
            .map(Balasan::Angka)
            .map_err(|_| GalatRedis::baru(format!("bilangan bulat Redis tidak terbaca: `{isi}`"))),
        "$" => {
            let panjang = isi.parse::<i64>().map_err(|_| {
                GalatRedis::baru(format!("panjang data Redis tidak terbaca: `{isi}`"))
            })?;
            if panjang < 0 {
                return Ok(Balasan::Data(None));
            }
            let panjang = panjang as usize;
            let mut data = vec![0u8; panjang + 2];
            r.read_exact(&mut data)
                .await
                .map_err(|e| GalatRedis::baru(format!("data Redis terpotong: {e}")))?;
            let isi = String::from_utf8_lossy(&data[..panjang]).to_string();
            Ok(Balasan::Data(Some(isi)))
        }
        lain => Err(GalatRedis::baru(format!(
            "tanda jawaban Redis `{lain}` tidak dikenal"
        ))),
    }
}

// ------------------------------------------------------------ pembatas Redis

/// Pembatas login berbagi pakai di Redis, dengan catatan memori sebagai jaring pengaman.
pub struct PembatasRedis {
    klien: KlienRedis,
    /// `ip_akun` atau `ip`: dipisah agar kedua pembatas tidak saling mengurangi jatah.
    jenis: &'static str,
    jendela: Duration,
    maks: usize,
    cadangan: LoginLimiter,
    galat: AtomicU64,
}

impl PembatasRedis {
    pub fn baru(
        url: &str,
        jenis: &'static str,
        jendela: Duration,
        maks: usize,
    ) -> Hasil<PembatasRedis> {
        let alamat = urai_url(url)?;
        Ok(PembatasRedis {
            klien: KlienRedis::baru(alamat),
            jenis,
            jendela,
            maks,
            cadangan: LoginLimiter::dengan_batas(jendela, maks),
            galat: AtomicU64::new(0),
        })
    }

    /// Kunci Redis untuk satu klien. Lihat [`sidik`] soal pemendekan.
    fn kunci(&self, kunci: &str) -> String {
        format!("po-extract:login:{}:{}", self.jenis, sidik(kunci))
    }

    fn jendela_ms(&self) -> i64 {
        i64::try_from(self.jendela.as_millis()).unwrap_or(i64::MAX)
    }

    /// Catat kegagalan di Redis; jatuh ke memori bila Redis galat.
    async fn catat_gagal(&self, kunci: &str) -> bool {
        match self.catat_gagal_redis(kunci).await {
            Ok(terbatas) => terbatas,
            Err(e) => self.jatuh_ke_memori(kunci, &e, true),
        }
    }

    async fn catat_gagal_redis(&self, kunci: &str) -> Hasil<bool> {
        let k = self.kunci(kunci);
        let jendela = self.jendela_ms().to_string();
        let n = self.klien.perintah_angka(&["INCR", &k]).await?;
        if n == 1 {
            // Hitungan pertama: pasang kedaluwarsa. Bila langkah ini gagal, kunci tanpa TTL
            // akan memblokir alamat itu **selamanya** — jadi hapus dan laporkan galat
            // (pemanggil jatuh ke memori) alih-alih membiarkannya.
            if let Err(e) = self.klien.perintah_angka(&["PEXPIRE", &k, &jendela]).await {
                let _ = self.klien.perintah_angka(&["DEL", &k]).await;
                return Err(e);
            }
        } else if n as usize > self.maks {
            // Jaring pengaman untuk kunci yang terlanjur tanpa TTL (proses mati tepat di
            // antara INCR dan PEXPIRE). Tanpa `PTTL`, satu key permanen = blokir permanen.
            if self.klien.perintah_angka(&["PTTL", &k]).await? == -1 {
                self.klien
                    .perintah_angka(&["PEXPIRE", &k, &jendela])
                    .await?;
            }
        }
        Ok(n as usize > self.maks)
    }

    async fn diblokir(&self, kunci: &str) -> bool {
        let k = self.kunci(kunci);
        match self.klien.perintah(&["GET", &k]).await {
            Ok(Balasan::Data(None)) | Ok(Balasan::Teks(_)) | Ok(Balasan::Angka(0)) => false,
            Ok(Balasan::Data(Some(v))) => v.trim().parse::<i64>().unwrap_or(0) as usize > self.maks,
            Ok(Balasan::Angka(n)) => n as usize > self.maks,
            Err(e) => self.jatuh_ke_memori(kunci, &e, false),
        }
    }

    async fn lupakan(&self, kunci: &str) {
        let k = self.kunci(kunci);
        if let Err(e) = self.klien.perintah_angka(&["DEL", &k]).await {
            self.galat.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(galat = %e, "pembatas login: Redis galat saat menghapus catatan");
            self.cadangan.lupakan(kunci);
        }
    }

    /// Perilaku saat Redis tidak dapat dipakai: catat di memori proses, naikkan penghitung,
    /// dan beri tahu operator satu kali per kejadian. Perlindungan jadi per-proses lagi,
    /// bukan hilang.
    fn jatuh_ke_memori(&self, kunci: &str, e: &GalatRedis, hitung: bool) -> bool {
        self.galat.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(
            galat = %e,
            "pembatas login: Redis tidak dapat dipakai — memakai catatan memori proses"
        );
        if hitung {
            self.cadangan.catat_gagal(kunci)
        } else {
            self.cadangan.diblokir(kunci)
        }
    }

    pub fn galat(&self) -> u64 {
        self.galat.load(Ordering::Relaxed)
    }
}

// ------------------------------------------------------------------- fasad

/// Pembatas login yang dipakai handler: memori (satu proses) atau Redis (banyak proses).
pub enum Pembatas {
    Memori(LoginLimiter),
    // Di-`Box` karena `Pembatas` disimpan di `AppState`: tanpa kotak, varian Redis (satu
    // klien + mutex + cadangan memori ≈ 350 byte) membuat **setiap** `Pembatas` — termasuk
    // yang memori — sebesar itu. Clippy menandainya sebagai `large_enum_variant`, dan
    // alasan mengikuti saran itu memang benar: `AppState` di-`Clone` per request.
    Redis(Box<PembatasRedis>),
}

impl Pembatas {
    pub fn memori(jendela: Duration, maks: usize) -> Self {
        Pembatas::Memori(LoginLimiter::dengan_batas(jendela, maks))
    }

    pub fn redis(url: &str, jenis: &'static str, jendela: Duration, maks: usize) -> Hasil<Self> {
        PembatasRedis::baru(url, jenis, jendela, maks).map(|p| Pembatas::Redis(Box::new(p)))
    }

    /// `"memori"` atau `"redis"` — dipakai baris log start dan `/metrics`.
    pub fn mode(&self) -> &'static str {
        match self {
            Pembatas::Memori(_) => "memori",
            Pembatas::Redis(_) => "redis",
        }
    }

    pub async fn diblokir(&self, kunci: &str) -> bool {
        match self {
            Pembatas::Memori(l) => l.diblokir(kunci),
            Pembatas::Redis(l) => l.diblokir(kunci).await,
        }
    }

    pub async fn catat_gagal(&self, kunci: &str) -> bool {
        match self {
            Pembatas::Memori(l) => l.catat_gagal(kunci),
            Pembatas::Redis(l) => l.catat_gagal(kunci).await,
        }
    }

    pub async fn lupakan(&self, kunci: &str) {
        match self {
            Pembatas::Memori(l) => l.lupakan(kunci),
            Pembatas::Redis(l) => l.lupakan(kunci).await,
        }
    }

    /// Jumlah kunci yang dipegang **proses ini**.
    ///
    /// `None` untuk Redis: hitungannya milik layanan bersama, dan menghitungnya butuh
    /// `SCAN` seluruh basis data — biaya yang tidak pantas dibayar oleh `/metrics` yang
    /// dirayapi tiap 15 detik. Lebih baik tidak melaporkan apa pun daripada melaporkan 0.
    pub fn jumlah_kunci(&self) -> Option<usize> {
        match self {
            Pembatas::Memori(l) => Some(l.jumlah_kunci()),
            Pembatas::Redis(_) => None,
        }
    }

    /// Jumlah kejadian "Redis galat, jatuh ke memori" sejak proses hidup.
    pub fn galat_redis(&self) -> u64 {
        match self {
            Pembatas::Memori(_) => 0,
            Pembatas::Redis(l) => l.galat(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    // ------------------------------------------------------- server Redis palsu

    /// Redis palsu secukupnya: `PING`, `AUTH`, `SELECT`, `INCR`, `PEXPIRE`, `PTTL`, `GET`, `DEL`.
    ///
    /// Tujuannya bukan meniru Redis, melainkan membuktikan **byte yang dikirim klien ini**
    /// dan cara klien membaca jawabannya. Uji terhadap Redis sungguhan akan menuntut
    /// layanan tambahan di CI; yang diuji di sini justru bagian yang mudah salah.
    /// Isi server palsu: kunci → (hitungan, TTL sisa dalam ms atau `None`).
    ///
    /// Dinamai agar clippy tidak menuntut `type_complexity` pada setiap tanda tangan uji —
    /// dan agar maksud tupelnya terbaca tanpa membuka komentar.
    type PetaRedis = HashMap<String, (i64, Option<i64>)>;
    type IsiRedis = Arc<std::sync::Mutex<PetaRedis>>;

    struct RedisPalsu {
        alamat: String,
        isi: IsiRedis,
        perintah_dilihat: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl RedisPalsu {
        async fn mulai() -> RedisPalsu {
            let pendengar = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let alamat = pendengar.local_addr().unwrap().to_string();
            let isi: IsiRedis = Arc::new(std::sync::Mutex::new(HashMap::new()));
            let dilihat = Arc::new(std::sync::Mutex::new(Vec::new()));
            let (isi2, dilihat2) = (isi.clone(), dilihat.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((aliran, _)) = pendengar.accept().await else {
                        return;
                    };
                    let (isi, dilihat) = (isi2.clone(), dilihat2.clone());
                    tokio::spawn(async move {
                        let mut r = BufReader::new(aliran);
                        loop {
                            let Some(args) = baca_perintah(&mut r).await else {
                                return;
                            };
                            if args.is_empty() {
                                return;
                            }
                            dilihat
                                .lock()
                                .unwrap()
                                .push(args.first().cloned().unwrap_or_default());
                            let jawab = jawab_perintah(&args, &isi);
                            let _ = r.get_mut().write_all(jawab.as_bytes()).await;
                        }
                    });
                }
            });
            RedisPalsu {
                alamat,
                isi,
                perintah_dilihat: dilihat,
            }
        }

        fn url(&self) -> String {
            format!("redis://{}", self.alamat)
        }

        fn perintah(&self) -> Vec<String> {
            self.perintah_dilihat.lock().unwrap().clone()
        }

        fn isi_mentah(&self, kunci: &str) -> Option<(i64, Option<i64>)> {
            self.isi.lock().unwrap().get(kunci).copied()
        }

        fn kunci_pertama(&self) -> Option<String> {
            self.isi.lock().unwrap().keys().next().cloned()
        }
    }

    async fn baca_perintah(r: &mut BufReader<TcpStream>) -> Option<Vec<String>> {
        let mut baris = String::new();
        if r.read_line(&mut baris).await.ok()? == 0 {
            return None;
        }
        let n: usize = baris.trim().trim_start_matches('*').parse().ok()?;
        let mut args = Vec::with_capacity(n);
        for _ in 0..n {
            let mut l = String::new();
            r.read_line(&mut l).await.ok()?;
            let panjang: usize = l.trim().trim_start_matches('$').parse().ok()?;
            let mut data = vec![0u8; panjang + 2];
            r.read_exact(&mut data).await.ok()?;
            args.push(String::from_utf8(data[..panjang].to_vec()).ok()?);
        }
        Some(args)
    }

    fn jawab_perintah(args: &[String], isi: &std::sync::Mutex<PetaRedis>) -> String {
        let nama = args[0].to_ascii_uppercase();
        match nama.as_str() {
            "PING" => "+PONG\r\n".to_string(),
            "AUTH" | "SELECT" => "+OK\r\n".to_string(),
            "INCR" => {
                let mut m = isi.lock().unwrap();
                let e = m.entry(args[1].clone()).or_insert((0, None));
                e.0 += 1;
                format!(":{}\r\n", e.0)
            }
            "PEXPIRE" => {
                let ms: i64 = args[2].parse().unwrap_or(0);
                let mut m = isi.lock().unwrap();
                match m.get_mut(&args[1]) {
                    Some(e) => {
                        e.1 = Some(ms);
                        ":1\r\n".to_string()
                    }
                    None => ":0\r\n".to_string(),
                }
            }
            "PTTL" => {
                let m = isi.lock().unwrap();
                match m.get(&args[1]) {
                    None => ":-2\r\n".to_string(),
                    Some((_, None)) => ":-1\r\n".to_string(),
                    Some((_, Some(ms))) => format!(":{ms}\r\n"),
                }
            }
            "GET" => {
                let m = isi.lock().unwrap();
                match m.get(&args[1]) {
                    None => "$-1\r\n".to_string(),
                    Some((n, _)) => {
                        let s = n.to_string();
                        format!("${}\r\n{}\r\n", s.len(), s)
                    }
                }
            }
            "DEL" => {
                let mut m = isi.lock().unwrap();
                let ada = m.remove(&args[1]).is_some();
                if ada {
                    ":1\r\n".to_string()
                } else {
                    ":0\r\n".to_string()
                }
            }
            lain => format!("-ERR perintah `{lain}` tidak dikenal di server palsu\r\n"),
        }
    }

    // ------------------------------------------------------------------ url

    #[test]
    fn url_lengkap_dibaca() {
        let a = urai_url("redis://pengguna:rahasia@redis.internal:6380/2").unwrap();
        assert_eq!(a.host, "redis.internal");
        assert_eq!(a.port, 6380);
        assert_eq!(a.pengguna.as_deref(), Some("pengguna"));
        assert_eq!(a.sandi.as_deref(), Some("rahasia"));
        assert_eq!(a.db, Some(2));
    }

    #[test]
    fn url_tanpa_port_memakai_6379() {
        assert_eq!(urai_url("redis://redis").unwrap().port, 6379);
        assert_eq!(urai_url("redis://127.0.0.1").unwrap().host, "127.0.0.1");
    }

    #[test]
    fn url_sandi_saja_diterima() {
        let a = urai_url("redis://rahasia@127.0.0.1:6379").unwrap();
        assert_eq!(a.sandi.as_deref(), Some("rahasia"));
        assert_eq!(a.pengguna, None);
    }

    #[test]
    fn url_ipv6_berkurung_siku() {
        let a = urai_url("redis://[::1]:6380").unwrap();
        assert_eq!(a.host, "::1");
        assert_eq!(a.port, 6380);
        assert_eq!(a.alamat(), "[::1]:6380");
    }

    #[test]
    fn rediss_ditolak_dengan_alasan() {
        let g = urai_url("rediss://redis:6379").unwrap_err();
        assert!(g.to_string().contains("TLS"), "{g}");
    }

    #[test]
    fn port_bukan_angka_ditolak() {
        assert!(urai_url("redis://redis:abc").is_err());
        assert!(urai_url("redis://:").is_err());
    }

    #[test]
    fn skema_asing_ditolak() {
        assert!(urai_url("http://redis:6379").is_err());
    }

    // ------------------------------------------------------------------ kunci

    #[test]
    fn sidik_pendek_dan_stabil() {
        let panjang = "a".repeat(1000);
        assert_eq!(sidik(&panjang).len(), 16);
        assert_eq!(sidik("sama"), sidik("sama"));
        assert_ne!(sidik("a"), sidik("b"));
        // Email panjang tidak boleh menjadi kunci Redis panjang.
        assert_eq!(
            format!("po-extract:login:ip_akun:{}", sidik(&panjang)).len(),
            "po-extract:login:ip_akun:".len() + 16
        );
    }

    // ------------------------------------------------------- perilaku pembatas

    #[tokio::test]
    async fn blokir_setelah_batas_dan_lupakan_membuka() {
        let s = RedisPalsu::mulai().await;
        let p = Pembatas::redis(&s.url(), "ip_akun", Duration::from_secs(900), 3).unwrap();
        assert_eq!(p.mode(), "redis");

        for i in 1..=3 {
            assert!(!p.catat_gagal("10.0.0.1|a@b.c").await, "kegagalan ke-{i}");
            assert!(!p.diblokir("10.0.0.1|a@b.c").await);
        }
        assert!(
            p.catat_gagal("10.0.0.1|a@b.c").await,
            "kegagalan ke-4 harus memblokir"
        );
        assert!(p.diblokir("10.0.0.1|a@b.c").await);

        // Klien lain tidak terpengaruh.
        assert!(!p.diblokir("10.0.0.2|a@b.c").await);

        p.lupakan("10.0.0.1|a@b.c").await;
        assert!(!p.diblokir("10.0.0.1|a@b.c").await);
        assert_eq!(
            p.galat_redis(),
            0,
            "jalur normal tidak boleh menaikkan penghitung galat"
        );
    }

    #[tokio::test]
    async fn kedaluwarsa_dipasang_pada_hitungan_pertama_saja() {
        let s = RedisPalsu::mulai().await;
        let p = Pembatas::redis(&s.url(), "ip", Duration::from_secs(60), 10).unwrap();
        p.catat_gagal("1.2.3.4").await;

        let kunci = s.kunci_pertama().expect("kunci tersimpan");
        let (n, ttl) = s.isi_mentah(&kunci).unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            ttl,
            Some(60_000),
            "TTL dipasang 60 detik sejak kegagalan pertama"
        );

        p.catat_gagal("1.2.3.4").await;
        let (n, ttl) = s.isi_mentah(&kunci).unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            ttl,
            Some(60_000),
            "kegagalan berikutnya tidak memperpanjang jendela"
        );
    }

    #[tokio::test]
    async fn kunci_tanpa_ttl_diperbaiki() {
        let s = RedisPalsu::mulai().await;
        let p = Pembatas::redis(&s.url(), "ip", Duration::from_secs(30), 1).unwrap();
        // Kunci "warisan" dari proses yang mati antara INCR dan PEXPIRE: hitungan ada,
        // TTL tidak. Perbaikan sengaja hanya dilakukan ketika hitungan **sudah** melewati
        // batas — menambah `PTTL` di setiap kegagalan berarti satu perjalanan pulang-pergi
        // tambahan pada jalur yang paling sering dipakai penyerang.
        assert!(!p.catat_gagal("x").await);
        let kunci = s.kunci_pertama().unwrap();
        s.isi.lock().unwrap().get_mut(&kunci).unwrap().1 = None;

        let terbatas = p.catat_gagal("x").await;
        assert!(terbatas, "hitungan ke-2 untuk batas 1 harus memblokir");
        let (_, ttl) = s.isi_mentah(&kunci).unwrap();
        assert_eq!(
            ttl,
            Some(30_000),
            "TTL harus dipasang ulang, kalau tidak alamat itu terblokir selamanya"
        );
    }

    #[tokio::test]
    async fn redis_mati_jatuh_ke_memori_dan_tercatat() {
        // Port yang tidak ada yang mendengarkan: sambungan ditolak.
        let p = Pembatas::redis("redis://127.0.0.1:1", "ip", Duration::from_secs(900), 2)
            .expect("url sah walau servernya tidak ada");
        assert!(!p.catat_gagal("k").await);
        assert!(!p.catat_gagal("k").await);
        assert!(
            p.catat_gagal("k").await,
            "perlindungan tidak boleh hilang total saat Redis mati"
        );
        assert!(p.diblokir("k").await);
        assert!(
            p.galat_redis() >= 3,
            "setiap galat harus terlihat di /metrics"
        );

        p.lupakan("k").await;
        assert!(
            !p.diblokir("k").await,
            "lupakan juga harus berlaku di catatan memori"
        );
    }

    #[tokio::test]
    async fn dua_proses_berbagi_hitungan() {
        // Inti alasan modul ini ada: dua instance terpisah melihat hitungan yang sama.
        let s = RedisPalsu::mulai().await;
        let a = Pembatas::redis(&s.url(), "ip_akun", Duration::from_secs(900), 2).unwrap();
        let b = Pembatas::redis(&s.url(), "ip_akun", Duration::from_secs(900), 2).unwrap();
        assert!(!a.catat_gagal("ip|akun").await);
        assert!(!b.catat_gagal("ip|akun").await);
        assert!(
            a.catat_gagal("ip|akun").await,
            "instance A melihat hitungan instance B"
        );
        assert!(b.diblokir("ip|akun").await);
    }

    #[tokio::test]
    async fn jenis_berbeda_tidak_berbagi_kunci() {
        let s = RedisPalsu::mulai().await;
        let akun = Pembatas::redis(&s.url(), "ip_akun", Duration::from_secs(900), 1).unwrap();
        let ip = Pembatas::redis(&s.url(), "ip", Duration::from_secs(900), 1).unwrap();
        assert!(!akun.catat_gagal("sama").await);
        assert!(
            !ip.catat_gagal("sama").await,
            "pembatas ip punya jatah sendiri"
        );
        assert!(akun.catat_gagal("sama").await);
        assert!(!ip.diblokir("sama").await);
    }

    #[tokio::test]
    async fn auth_dikirim_bila_url_membawa_sandi() {
        let s = RedisPalsu::mulai().await;
        let url = s.url().replace("redis://", "redis://pengguna:rahasia@");
        let p = Pembatas::redis(&url, "ip", Duration::from_secs(900), 5).unwrap();
        p.catat_gagal("k").await;
        let dilihat = s.perintah();
        assert_eq!(
            dilihat.first().map(String::as_str),
            Some("AUTH"),
            "{dilihat:?}"
        );
        assert!(dilihat.iter().any(|c| c == "INCR"), "{dilihat:?}");
    }

    #[tokio::test]
    async fn mode_memori_tetap_berjalan_dan_menghitung_kunci() {
        let p = Pembatas::memori(Duration::from_secs(900), 1);
        assert_eq!(p.mode(), "memori");
        assert_eq!(p.jumlah_kunci(), Some(0));
        assert!(!p.catat_gagal("a").await);
        assert!(p.catat_gagal("a").await);
        assert_eq!(p.jumlah_kunci(), Some(1));
        assert_eq!(p.galat_redis(), 0);
    }

    #[test]
    fn jumlah_kunci_redis_tidak_dilaporkan() {
        let p =
            Pembatas::redis("redis://127.0.0.1:6379", "ip", Duration::from_secs(60), 3).unwrap();
        assert_eq!(p.jumlah_kunci(), None);
    }
}
