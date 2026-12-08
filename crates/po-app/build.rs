//! Build script: memverifikasi `db/schema.sql` pada setiap build.
//!
//! Tujuannya menangkap kesalahan SQL (komentar salah, pernyataan rusak) **saat kompilasi**,
//! bukan saat demo di depan penguji. Pemeriksaan ini sengaja tidak menambah dependensi:
//! `cargo build` tidak boleh menuntut libsqlite3 hanya untuk memeriksa DDL.

use std::path::PathBuf;

fn main() {
    // Build script memang boleh gagal keras: kegagalan di sini berarti berkas skema rusak
    // dan seharusnya menghentikan build, bukan hanya memberi peringatan.
    let manifest_dir = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(v) => v,
        Err(_) => {
            println!("cargo:warning=CARGO_MANIFEST_DIR tidak tersedia; verifikasi skema dilewati");
            return;
        }
    };

    let schema_path = PathBuf::from(manifest_dir).join("../../db/schema.sql");
    println!("cargo:rerun-if-changed=../../db/schema.sql");
    println!("cargo:rerun-if-changed=../../migrations");

    let sql = match std::fs::read_to_string(&schema_path) {
        Ok(s) => s,
        Err(e) => {
            println!(
                "cargo:warning=tidak bisa membaca {}: {e}",
                schema_path.display()
            );
            return;
        }
    };

    if let Err(msg) = check_schema(&sql) {
        panic!("db/schema.sql tidak valid: {msg}");
    }
}

/// Pemeriksaan struktural DDL tanpa mesin SQL.
///
/// Aturan yang ditegakkan:
/// - komentar memakai `--` (SQLite tidak mengenal `#`);
/// - setiap pernyataan diawali `CREATE`/`PRAGMA`/`INSERT`;
/// - setidaknya ada 8 tabel (jumlah tabel pada rancangan di `docs/03`).
///
/// **Komentar dibuang sebelum memecah pernyataan.** Versi sebelumnya memecah SQL pada setiap
/// `;` lalu memeriksa apakah potongan dimulai dengan `--`; komentar di baris pertama skema
/// ikut terpotong dan potongan berikutnya diawali teks komentar — build gagal di CI
/// ("pernyataan tidak dikenal"), bukan karena skemanya salah.
fn check_schema(sql: &str) -> Result<(), String> {
    if sql
        .lines()
        .any(|l| l.trim_start().starts_with('#') && !l.trim_start().starts_with("#!"))
    {
        return Err("gunakan komentar SQL '--', bukan '#'".into());
    }

    let tanpa_komentar = buang_komentar(sql);
    let mut create_tables = 0usize;
    for stmt in tanpa_komentar.split(';') {
        let s = stmt.trim();
        if s.is_empty() {
            continue;
        }
        let upper = s.to_uppercase();
        if upper.starts_with("CREATE TABLE") {
            create_tables += 1;
        } else if upper.starts_with("CREATE INDEX")
            || upper.starts_with("CREATE UNIQUE INDEX")
            || upper.starts_with("PRAGMA")
            || upper.starts_with("INSERT")
            || upper.starts_with("CREATE TRIGGER")
            || upper.starts_with("CREATE VIEW")
        {
            // sah, tidak dihitung sebagai tabel
        } else {
            let first: String = s.lines().next().unwrap_or("").chars().take(60).collect();
            return Err(format!("pernyataan tidak dikenal: {first}"));
        }
    }

    if create_tables < 8 {
        return Err(format!(
            "hanya {create_tables} CREATE TABLE ditemukan; rancangan membutuhkan minimal 8"
        ));
    }

    Ok(())
}

/// Hapus komentar `--` sampai akhir baris, dengan menghormati string literal.
///
/// String literal penting: nilai seperti `'a--b'` bukan komentar. Tanpa penanganan ini,
/// pemeriksa bisa "menghapus" bagian pernyataan yang sebenarnya sah.
fn buang_komentar(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    for line in sql.lines() {
        let mut hasil = String::with_capacity(line.len());
        let mut dalam_string = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\'' => {
                    dalam_string = !dalam_string;
                    hasil.push(c);
                }
                '-' if !dalam_string && chars.peek() == Some(&'-') => break,
                _ => hasil.push(c),
            }
        }
        out.push_str(&hasil);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTOH: &str = "-- Skema contoh (komentar di baris pertama)\n\
                          PRAGMA foreign_keys = ON;\n\
                          CREATE TABLE a (id INTEGER PRIMARY KEY); -- komentar ekor\n\
                          CREATE TABLE b (id INTEGER);\n";

    #[test]
    fn komentar_di_baris_pertama_tidak_dianggap_pernyataan() {
        // Inilah yang memblokir CI: potongan setelah ';' diawali teks komentar.
        assert!(
            check_schema(CONTOH).is_err(),
            "contoh hanya punya 2 tabel (< 8)"
        );
        let pesan = check_schema(CONTOH).unwrap_err();
        assert!(
            !pesan.contains("pernyataan tidak dikenal"),
            "komentar tidak boleh dianggap pernyataan: {pesan}"
        );
    }

    #[test]
    fn komentar_hash_ditolak() {
        let sql = "# bukan komentar SQL\nCREATE TABLE a (id INTEGER);";
        assert!(check_schema(sql).unwrap_err().contains("--"));
    }

    #[test]
    fn tanda_minus_di_dalam_string_bukan_komentar() {
        // 'a--b' adalah nilai sah; tanpa menghormati string literal, sisanya ikut terhapus.
        let bersih = buang_komentar("INSERT INTO t VALUES ('a--b'); -- ekor");
        assert!(
            bersih.contains("'a--b'"),
            "isi string tidak boleh hilang: {bersih}"
        );
        assert!(!bersih.contains("ekor"));
    }

    #[test]
    fn skema_nyata_lolos_pemeriksaan() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../db/schema.sql");
        let sql = std::fs::read_to_string(&path).expect("db/schema.sql harus ada");
        check_schema(&sql).expect("db/schema.sql harus lolos pemeriksaan");
    }
}
