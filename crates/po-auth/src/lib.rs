//! # po-auth
//!
//! Autentikasi & otorisasi. Dua keputusan yang perlu dipertahankan saat sidang:
//!
//! ## 1. Kata sandi memakai **argon2id**, bukan hash cepat
//!
//! Skripsi ini menyimpan data pengadaan (nilai kontrak, vendor). Pelanggaran data berarti
//! kerugian nyata, sehingga hash harus lambat dan berbiaya memori. `argon2id` adalah
//! rekomendasi OWASP saat ini; parameter diambil dari contoh resmi crate `argon2`
//! (m=19456 KiB, t=2, p=1).
//!
//! ## 2. Sesi disimpan **di server**, bukan di dalam cookie
//!
//! Cookie hanya membawa **token acak 256-bit**; data sesi (peran, kedaluwarsa) hidup di
//! tabel `sessions`. Konsekuensinya: logout benar-benar mencabut akses (cookie self-contained
//! seperti JWT tidak bisa dicabut sebelum kedaluwarsa). Ini penting untuk sistem yang
//! memiliki peran "pimpinan" (hanya baca).
//!
//! Token disimpan **sudah di-hash** di database: bocornya tabel `sessions` tidak langsung
//! memberi penyerang sesi aktif.
#![forbid(unsafe_code)]

use std::time::{Duration, SystemTime};

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;

pub use po_db::models::UserRow;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("kata sandi salah atau pengguna tidak ditemukan")]
    InvalidCredentials,
    #[error("pengguna dinonaktifkan")]
    Inactive,
    #[error("sesi tidak valid atau sudah kedaluwarsa")]
    SessionExpired,
    #[error("tidak punya izin untuk tindakan ini")]
    Forbidden,
    #[error("kesalahan database: {0}")]
    Db(#[from] po_db::DbError),
    #[error("pengguna dengan email itu tidak ditemukan")]
    UserNotFound,
    #[error("kesalahan internal autentikasi: {0}")]
    Internal(String),
}

/// `?` pada query sqlx harus bisa berubah menjadi `AuthError`.
///
/// `AuthError` memiliki `Db(#[from] po_db::DbError)`, tetapi `sqlx::Error` **tidak**
/// otomatis bisa menjadi `AuthError` hanya karena `DbError` bisa — Rust tidak membuat
/// rantai konversi implisit. Tanpa `impl` ini, setiap `.await?` pada query di modul ini
/// gagal dikompilasi. Konversinya diteruskan ke `DbError` agar jenis galatnya tetap satu
/// (bukan dua varian "kesalahan database" yang berbeda).
impl From<sqlx::Error> for AuthError {
    fn from(e: sqlx::Error) -> Self {
        AuthError::Db(po_db::DbError::from(e))
    }
}

/// Peran pengguna. Urutan hak akses: Admin > Staf > Pimpinan (hanya baca).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    Staf,
    Pimpinan,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s.trim().to_lowercase().as_str() {
            "admin" => Some(Role::Admin),
            "staf" | "staff" => Some(Role::Staf),
            "pimpinan" => Some(Role::Pimpinan),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Staf => "staf",
            Role::Pimpinan => "pimpinan",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Admin => "Administrator",
            Role::Staf => "Staf Pengadaan",
            Role::Pimpinan => "Pimpinan",
        }
    }

    /// Boleh mengubah data (unggah, koreksi, setujui)?
    ///
    /// Pimpinan sengaja **tidak** boleh: perannya untuk memantau, bukan mengubah —
    /// pemisahan tugas (segregation of duties) yang lazim pada sistem pengadaan.
    pub fn can_write(self) -> bool {
        matches!(self, Role::Admin | Role::Staf)
    }

    pub fn is_admin(self) -> bool {
        matches!(self, Role::Admin)
    }
}

/// Hash kata sandi baru.
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    if password.chars().count() < 8 {
        return Err(AuthError::Internal(
            "kata sandi minimal 8 karakter".to_string(),
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AuthError::Internal(format!("gagal hash kata sandi: {e}")))
}

/// Verifikasi kata sandi terhadap hash tersimpan.
///
/// Mengembalikan `false` (bukan error) untuk kata sandi salah — perbedaan pesan untuk
/// "pengguna tidak ada" dan "kata sandi salah" akan membocorkan daftar akun.
pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum HashProblem {
    /// Hash bukan format PHC yang sah — biasanya tanda data rusak/placeholder salah tulis.
    FormatTidakSah(String),
    /// Parameter hash di luar batas aman (mis. memori ribuan MB) sehingga verifikasi
    /// ditolak pustaka argon2 *sebelum* kata sandi dibandingkan.
    ParameterDitolak(String),
    /// Hash sah dan bisa diverifikasi — artinya kegagalan login murni kata sandi salah.
    DapatDiverifikasi,
}

/// Periksa **mengapa** sebuah hash tidak dapat memverifikasi kata sandi apa pun.
///
/// Ini bukan jalur login (pesan ke pengguna tetap seragam), melainkan alat diagnosa:
/// tanpa ini, "kata sandi tidak cocok" bisa berarti tiga hal berbeda — format hash rusak,
/// parameter hash ditolak pustaka, atau kata sandi memang salah. Ditemukan saat uji e2e
/// di CI gagal login berulang tanpa petunjuk.
pub fn diagnose_hash(stored_hash: &str) -> HashProblem {
    let parsed = match PasswordHash::new(stored_hash) {
        Ok(p) => p,
        Err(e) => return HashProblem::FormatTidakSah(e.to_string()),
    };
    // Verifikasi dengan sandi uji: hash yang sah **selalu** menjawab
    // `Error::Password` (sandi tidak cocok). Galat lain berarti hash tidak dapat
    // diproses sama sekali — parameter di luar batas, algoritma tak dikenal, dsb.
    // Cara ini tidak perlu menyentuh tipe `Params`/`ParamsString` sama sekali.
    match Argon2::default().verify_password(b"kata-sandi-uji", &parsed) {
        Ok(()) => HashProblem::DapatDiverifikasi,
        Err(argon2::password_hash::Error::Password) => HashProblem::DapatDiverifikasi,
        Err(e) => HashProblem::ParameterDitolak(e.to_string()),
    }
}

/// Hasil login: pengguna + token sesi yang harus disimpan di cookie.
#[derive(Debug, Clone)]
pub struct LoginOutcome {
    pub user_id: i64,
    pub email: String,
    pub name: String,
    pub role: Role,
    pub token: String,
    pub expires_at: i64,
}

/// Login: verifikasi kredensial lalu buat sesi.
pub async fn login(
    pool: &sqlx::SqlitePool,
    email: &str,
    password: &str,
    session_ttl: Duration,
) -> Result<LoginOutcome, AuthError> {
    let user: Option<UserRow> =
        sqlx::query_as::<_, UserRow>("SELECT * FROM users WHERE lower(email) = lower(?1)")
            .bind(email.trim())
            .fetch_optional(pool)
            .await?;

    let Some(user) = user else {
        // Tetap jalankan verifikasi tiruan agar waktu respons tidak membocorkan
        // keberadaan akun (timing attack sederhana).
        let _ = verify_password(password, DUMMY_HASH);
        return Err(AuthError::InvalidCredentials);
    };

    if !verify_password(password, &user.password_hash) {
        return Err(AuthError::InvalidCredentials);
    }
    if user.is_active == 0 {
        return Err(AuthError::Inactive);
    }

    let role = Role::parse(&user.role).ok_or_else(|| {
        AuthError::Internal(format!("peran '{}' tidak dikenal di database", user.role))
    })?;

    let (token, token_hash) = new_session_token();
    let expires_at = now_unix() + session_ttl.as_secs() as i64;

    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at, created_at)
         VALUES (?1, ?2, ?3, datetime('now'))",
    )
    .bind(&token_hash)
    .bind(user.id)
    .bind(expires_at)
    .execute(pool)
    .await?;

    tracing::info!(user_id = user.id, role = role.as_str(), "login berhasil");

    Ok(LoginOutcome {
        user_id: user.id,
        email: user.email,
        name: user.name,
        role,
        token,
        expires_at,
    })
}

/// Sesi terverifikasi.
#[derive(Debug, Clone)]
pub struct Session {
    pub user_id: i64,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub expires_at: i64,
}

impl Session {
    /// Pastikan peran boleh menulis; selain itu `Forbidden`.
    pub fn require_write(&self) -> Result<(), AuthError> {
        if self.role.can_write() {
            Ok(())
        } else {
            Err(AuthError::Forbidden)
        }
    }

    pub fn require_admin(&self) -> Result<(), AuthError> {
        if self.role.is_admin() {
            Ok(())
        } else {
            Err(AuthError::Forbidden)
        }
    }
}

/// Validasi token sesi dari cookie. Token dibandingkan lewat hash-nya.
pub async fn verify_session(pool: &sqlx::SqlitePool, token: &str) -> Result<Session, AuthError> {
    if token.trim().is_empty() {
        return Err(AuthError::SessionExpired);
    }
    let token_hash = hash_token(token);

    let row: Option<(i64, i64, String, String, String, i64)> = sqlx::query_as(
        "SELECT s.user_id, s.expires_at, u.name, u.email, u.role, u.is_active
           FROM sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_hash = ?1",
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await?;

    let Some((user_id, expires_at, name, email, role, is_active)) = row else {
        return Err(AuthError::SessionExpired);
    };

    if expires_at < now_unix() || is_active == 0 {
        // Bersihkan sesi kedaluwarsa saat ditemukan (housekeeping gratis).
        let _ = sqlx::query("DELETE FROM sessions WHERE token_hash = ?1")
            .bind(&token_hash)
            .execute(pool)
            .await;
        return Err(AuthError::SessionExpired);
    }

    let role =
        Role::parse(&role).ok_or_else(|| AuthError::Internal("peran tidak dikenal".into()))?;

    Ok(Session {
        user_id,
        name,
        email,
        role,
        expires_at,
    })
}

/// Logout: hapus sesi (pencabutan seketika).
pub async fn logout(pool: &sqlx::SqlitePool, token: &str) -> Result<(), AuthError> {
    let token_hash = hash_token(token);
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?1")
        .bind(&token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

/// Hapus sesi kedaluwarsa (dipanggil berkala atau saat startup).
pub async fn purge_expired(pool: &sqlx::SqlitePool) -> Result<u64, AuthError> {
    let affected = sqlx::query("DELETE FROM sessions WHERE expires_at < ?1")
        .bind(now_unix())
        .execute(pool)
        .await?
        .rows_affected();
    Ok(affected)
}

/// Buat pengguna baru (dipakai CLI `create-user`).
pub async fn create_user(
    pool: &sqlx::SqlitePool,
    email: &str,
    name: &str,
    password: &str,
    role: Role,
) -> Result<i64, AuthError> {
    let hash = hash_password(password)?;
    let rec =
        sqlx::query("INSERT INTO users (email, name, password_hash, role) VALUES (?1, ?2, ?3, ?4)")
            .bind(email.trim().to_lowercase())
            .bind(name)
            .bind(hash)
            .bind(role.as_str())
            .execute(pool)
            .await
            .map_err(|e| match e {
                sqlx::Error::Database(db) if db.message().contains("UNIQUE") => {
                    AuthError::Internal(format!("email {email} sudah terdaftar"))
                }
                other => AuthError::Db(po_db::DbError::Sqlx(other)),
            })?;
    Ok(rec.last_insert_rowid())
}

/// Ringkasan satu pengguna untuk `po-app users` — sengaja **tanpa** hash kata sandi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInfo {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub role: String,
    pub is_active: bool,
    pub created_at: String,
}

/// Hasil `reset_password`: id pengguna dan berapa sesi lamanya yang dicabut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetOutcome {
    pub user_id: i64,
    pub sessions_revoked: u64,
}

/// Daftar seluruh pengguna, urut id.
///
/// Kenapa perlu: sebelum ini satu-satunya cara mengetahui akun mana yang ada adalah
/// membuka berkas SQLite dengan alat lain. Akibatnya, "login gagal" tidak bisa dibedakan
/// antara "akun tidak ada" dan "sandi salah" dari sisi operator — persis kebuntuan yang
/// pernah terjadi saat penyiapan Docker.
pub async fn list_users(pool: &sqlx::SqlitePool) -> Result<Vec<UserInfo>, AuthError> {
    let baris: Vec<(i64, String, String, String, i64, String)> = sqlx::query_as(
        "SELECT id, email, name, role, is_active, created_at FROM users ORDER BY id ASC",
    )
    .fetch_all(pool)
    .await?;

    Ok(baris
        .into_iter()
        .map(|(id, email, name, role, is_active, created_at)| UserInfo {
            id,
            email,
            name,
            role,
            is_active: is_active != 0,
            created_at,
        })
        .collect())
}

/// Setel ulang kata sandi pengguna yang **sudah ada**, lalu cabut seluruh sesinya.
///
/// Mencabut sesi bukan kemewahan: sandi diganti justru ketika pemiliknya lupa atau
/// menduga sandi bocor. Sesi lama yang masih hidup membuat penggantian itu tidak ada
/// gunanya — perangkat yang sudah masuk tetap masuk.
pub async fn reset_password(
    pool: &sqlx::SqlitePool,
    email: &str,
    password: &str,
) -> Result<ResetOutcome, AuthError> {
    let hash = hash_password(password)?;

    let baris: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM users WHERE lower(email) = lower(?1)")
            .bind(email.trim())
            .fetch_optional(pool)
            .await?;
    let Some((user_id,)) = baris else {
        return Err(AuthError::UserNotFound);
    };

    sqlx::query("UPDATE users SET password_hash = ?1 WHERE id = ?2")
        .bind(&hash)
        .bind(user_id)
        .execute(pool)
        .await?;

    let dicabut = sqlx::query("DELETE FROM sessions WHERE user_id = ?1")
        .bind(user_id)
        .execute(pool)
        .await?
        .rows_affected();

    Ok(ResetOutcome {
        user_id,
        sessions_revoked: dicabut,
    })
}

// ---------------------------------------------------------------------------
// Token & utilitas
// ---------------------------------------------------------------------------

/// Hash kata sandi tiruan untuk menyamakan waktu respons saat akun tidak ada.
/// Nilainya tidak pernah cocok dengan kata sandi apa pun yang wajar.
const DUMMY_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";

/// Buat token sesi acak 256-bit (hex) beserta hash SHA-256-nya untuk disimpan.
pub fn new_session_token() -> (String, String) {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let hash = hash_token(&token);
    (token, hash)
}

/// Hash token sesi dengan SHA-256.
///
/// Token sudah acak 256-bit sehingga tidak dapat ditebak; hashing di sini bertujuan agar
/// bocornya isi tabel `sessions` tidak langsung memberi sesi aktif. SHA-256 dipilih
/// (bukan argon2) karena verifikasi terjadi **setiap request** — harus murah — dan
/// implementasinya sudah ada di crate ini (lihat `sha256_hex`).
pub fn hash_token(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// SHA-256 murni-Rust (FIPS 180-4).
///
/// Ditulis sendiri (≈40 baris) daripada menambah crate `sha2`: kebutuhan proyek hanya
/// satu fungsi, dan dengan cara ini tidak ada dependensi kriptografi tambahan yang perlu
/// diaudit. Diuji terhadap vektor uji standar di bagian test.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    // Padding: 0x80, lalu nol, lalu panjang bit 64-bit big-endian.
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks(4).enumerate().take(16) {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_dan_verifikasi_kata_sandi() {
        let hash = hash_password("Rahasia123!").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("Rahasia123!", &hash));
        assert!(!verify_password("salah", &hash));
    }

    #[test]
    fn hash_berbeda_untuk_kata_sandi_sama() {
        // Salt acak: dua hash dari sandi yang sama harus berbeda (anti rainbow table).
        let a = hash_password("Rahasia123!").unwrap();
        let b = hash_password("Rahasia123!").unwrap();
        assert_ne!(a, b);
        assert!(verify_password("Rahasia123!", &a));
        assert!(verify_password("Rahasia123!", &b));
    }

    #[test]
    fn kata_sandi_pendek_ditolak() {
        assert!(hash_password("pendek").is_err());
        assert!(hash_password("12345678").is_ok());
    }

    #[test]
    fn hash_rusak_tidak_pernah_panic() {
        assert!(!verify_password("apa saja", "bukan-hash"));
        assert!(!verify_password("apa saja", ""));
        assert!(!verify_password("apa saja", DUMMY_HASH));
    }

    #[test]
    fn peran_parsing_dan_hak_akses() {
        assert_eq!(Role::parse("Admin"), Some(Role::Admin));
        assert_eq!(Role::parse(" STAF "), Some(Role::Staf));
        assert_eq!(Role::parse("pimpinan"), Some(Role::Pimpinan));
        assert_eq!(Role::parse("tamu"), None);

        assert!(Role::Admin.can_write());
        assert!(Role::Staf.can_write());
        assert!(!Role::Pimpinan.can_write(), "pimpinan hanya baca");
        assert!(Role::Admin.is_admin());
        assert!(!Role::Staf.is_admin());
    }

    #[test]
    fn sesi_pimpinan_tidak_boleh_menulis() {
        let s = Session {
            user_id: 1,
            name: "P".into(),
            email: "p@x".into(),
            role: Role::Pimpinan,
            expires_at: i64::MAX,
        };
        assert!(s.require_write().is_err());
        assert!(s.require_admin().is_err());

        let staf = Session {
            role: Role::Staf,
            ..s.clone()
        };
        assert!(staf.require_write().is_ok());
        assert!(staf.require_admin().is_err());
    }

    #[test]
    fn token_sesi_acak_dan_panjang_benar() {
        let (t1, h1) = new_session_token();
        let (t2, _) = new_session_token();
        assert_eq!(t1.len(), 64, "256-bit dalam hex");
        assert_ne!(t1, t2, "token harus acak");
        assert_eq!(h1, hash_token(&t1));
        assert_ne!(h1, t1, "hash tidak boleh sama dengan token");
    }

    #[test]
    fn hash_token_deterministik() {
        assert_eq!(hash_token("abc"), hash_token("abc"));
        assert_ne!(hash_token("abc"), hash_token("abd"));
        assert_eq!(hash_token("abc").len(), 64);
    }

    #[test]
    fn sha256_cocok_dengan_vektor_uji_standar() {
        // Vektor uji NIST FIPS 180-4.
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
    }

    #[test]
    fn sha256_menangani_panjang_blok_tepi() {
        // 55 = panjang maksimum sebelum padding melompati blok; 56/64 memaksa blok kedua.
        for n in [55usize, 56, 63, 64, 128] {
            // `vec!` di sini bukan pemborosan: panjangnya nilai runtime, sehingga `[b'x'; n]`
            // (array dengan panjang konstanta) tidak dapat dipakai.
            let data = vec![b'x'; n];
            let out = sha256_hex(&data);
            assert_eq!(out.len(), 64, "panjang {n} harus menghasilkan 64 hex");
        }
        assert_ne!(sha256_hex(&[b'x'; 55]), sha256_hex(&[b'x'; 56]));
    }

    #[test]
    fn hash_token_memakai_sha256() {
        // Token disimpan sebagai SHA-256 penuh (64 heksadesimal), bukan potongan.
        let (token, hash) = new_session_token();
        assert_eq!(hash, sha256_hex(token.as_bytes()));
        assert_eq!(hash.len(), 64);
    }

    #[test]
    fn now_unix_masuk_akal() {
        let n = now_unix();
        // setelah 2024-01-01 dan sebelum 2100
        assert!(n > 1_700_000_000);
        assert!(n < 4_102_444_800);
    }
}
