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
/// - setiap pernyataan diawali `CREATE`/`PRAGMA`/`--`;
/// - setidaknya ada 8 tabel (jumlah tabel pada rancangan di `docs/03`).
fn check_schema(sql: &str) -> Result<(), String> {
    if sql
        .lines()
        .any(|l| l.trim_start().starts_with('#') && !l.trim_start().starts_with("#!"))
    {
        return Err("gunakan komentar SQL '--', bukan '#'".into());
    }

    let mut create_tables = 0usize;
    for stmt in sql.split(';') {
        let s = stmt.trim();
        if s.is_empty() || s.starts_with("--") {
            continue;
        }
        let upper = s.to_uppercase();
        if upper.starts_with("CREATE TABLE") {
            create_tables += 1;
        } else if upper.starts_with("CREATE INDEX")
            || upper.starts_with("CREATE UNIQUE INDEX")
            || upper.starts_with("PRAGMA")
            || upper.starts_with("INSERT")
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
