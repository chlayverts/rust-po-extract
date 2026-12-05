#!/usr/bin/env python3
"""Pastikan `db/schema.sql` dan rangkaian `migrations/*.sql` menghasilkan struktur yang sama.

Dua sumber DDL memang disengaja:
  - `db/schema.sql`   : versi baca-manusia, dipakai di BAB 4 dan untuk membangun DB cepat;
  - `migrations/*.sql`: versi yang dijalankan `sqlx` (produksi).

Risikonya: keduanya bisa menyimpang tanpa disadari, dan aplikasi lalu berjalan di atas
skema yang berbeda dari yang didokumentasikan. Skrip ini menutup celah itu.

Sejak migrasi 0003, "sama" berarti **bentuk akhir setelah seluruh migrasi diterapkan**,
bukan perbandingan satu-ke-satu dengan `0001`. Versi sebelumnya membandingkan tiap berkas
secara terpisah, sehingga setiap migrasi `ALTER TABLE` pasti dilaporkan menyimpang —
padahal bentuk akhirnya justru benar. Yang diperiksa sekarang:
  1. `schema.sql` vs bentuk akhir migrasi (nama objek + definisi), di mana kolom hasil
     `ALTER TABLE ... ADD COLUMN` dikeluarkan dulu dari `schema.sql` sebelum dibandingkan
     dengan `CREATE TABLE` aslinya;
  2. setiap kolom `ALTER TABLE` benar-benar ada di `schema.sql` (supaya kolom baru tidak
     hanya hidup di salah satu sumber).

Skrip ini **tidak** menjalankan SQL apa pun; perbandingannya tekstual, jadi jalan tanpa
SQLite maupun toolchain Rust.

Pemakaian: python3 tools/db/check_schema_parity.py
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "db" / "schema.sql"
MIGRATIONS_DIR = ROOT / "migrations"


def migration_paths() -> list[Path]:
    """Semua migrasi, terurut nama (0001, 0002, ...)."""
    return sorted(MIGRATIONS_DIR.glob("*.sql"))


def strip_comments(path: Path) -> str:
    return re.sub(r"--[^\n]*", "", path.read_text(encoding="utf-8"))


def statements(path: Path) -> dict[str, str]:
    """Petakan nama objek -> pernyataan dengan spasi tunggal.

    Spasi dirapikan (tidak dibuang sama sekali) karena dua alasan sekaligus:
    perbedaan spasi tidak berpengaruh pada struktur, **tetapi** batas antar-token masih
    dibutuhkan untuk mengenali nama kolom (`id INTEGER` vs `idINTEGER`). Perbandingan
    akhir dilakukan pada bentuk tanpa spasi lewat [`compact`].
    """
    text = strip_comments(path)
    out: dict[str, str] = {}
    for raw in text.split(";"):
        stmt = " ".join(raw.split())
        if not stmt:
            continue
        m = re.match(
            r"(?:CREATE\s+(?:UNIQUE\s+)?(?:TABLE|INDEX))\s+(?:IF\s+NOT\s+EXISTS\s+)?(\w+)",
            stmt,
        )
        if not m:
            continue  # PRAGMA dan sejenisnya bukan bagian struktur tabel
        out[m.group(1)] = stmt.replace("IF NOT EXISTS", "")
    return out


def compact(stmt: str) -> str:
    """Bentuk pembanding: seluruh spasi dibuang (`('a', 'b')` = `('a','b')`)."""
    return re.sub(r"\s+", "", stmt)


def alter_add_columns(path: Path) -> list[tuple[str, str]]:
    """Daftar `(tabel, kolom)` dari setiap `ALTER TABLE ... ADD COLUMN` di satu migrasi."""
    text = strip_comments(path)
    return [
        (m.group(1).lower(), m.group(2).lower())
        for m in re.finditer(
            r"ALTER\s+TABLE\s+(\w+)\s+ADD\s+COLUMN\s+(\w+)", text, re.IGNORECASE
        )
    ]


def split_create_table(stmt: str) -> tuple[str, list[str], str]:
    """Pisahkan `CREATE TABLE` menjadi (awalan, definisi kolom, akhiran).

    Dipecah pada koma **kedalaman 0** saja: `CHECK (x IN ('a','b'))` berisi koma yang
    bukan pemisah kolom, dan pemisahan naif akan memotong constraint di tengah.
    """
    start = stmt.find("(")
    if start < 0:
        return stmt, [], ""
    depth = 0
    end = -1
    for i in range(start, len(stmt)):
        c = stmt[i]
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                end = i
                break
    if end < 0:
        return stmt, [], ""

    body = stmt[start + 1 : end]
    cols: list[str] = []
    depth = 0
    cur = ""
    for c in body:
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        if c == "," and depth == 0:
            cols.append(cur)
            cur = ""
        else:
            cur += c
    if cur:
        cols.append(cur)
    return stmt[: start + 1], cols, stmt[end:]


def column_name(definisi: str) -> str:
    """Nama kolom = pengenal pertama pada definisi (`id INTEGER ...` → `id`)."""
    # Definisi kolom hasil pemisahan masih membawa spasi pemisah di depannya; tanpa
    # `lstrip`, regex yang berjangkar di awal tidak pernah cocok dan setiap kolom
    # dianggap "tanpa nama" — pemeriksaan kolom ALTER lalu selalu gagal.
    m = re.match(r"[A-Za-z_][A-Za-z0-9_]*", definisi.strip())
    return m.group(0).lower() if m else ""


def without_columns(stmt: str, kolom: set[str]) -> str:
    """Bentuk `CREATE TABLE` tanpa kolom tertentu (yang datang lewat `ALTER TABLE`)."""
    prefix, cols, suffix = split_create_table(stmt)
    kept = [c for c in cols if column_name(c) not in kolom]
    return prefix + ",".join(kept) + suffix


def main() -> int:
    if not SCHEMA.exists():
        print(f"✘ berkas tidak ditemukan: {SCHEMA}", file=sys.stderr)
        return 1
    migrations = migration_paths()
    if not migrations:
        print("✘ tidak ada migrasi ditemukan", file=sys.stderr)
        return 1

    a = statements(SCHEMA)
    b: dict[str, str] = {}
    for m in migrations:
        b.update(statements(m))

    # Kolom yang masuk lewat ALTER, per tabel.
    alter: dict[str, set[str]] = {}
    for m in migrations:
        for tabel, kolom in alter_add_columns(m):
            alter.setdefault(tabel, set()).add(kolom)

    print(f"objek di schema.sql : {len(a)}")
    print(f"objek di migrasi    : {len(b)} ({', '.join(m.name for m in migrations)})")
    if alter:
        daftar = ", ".join(f"{t}.{k}" for t, ks in sorted(alter.items()) for k in sorted(ks))
        print(f"kolom ALTER TABLE   : {len(alter)} tabel ({daftar})")

    # Bandingkan bentuk akhir: kolom ALTER dikeluarkan dari schema.sql lebih dulu,
    # lalu keduanya dibandingkan tanpa spasi.
    berbeda: list[str] = []
    for k in sorted(set(a) & set(b)):
        target = without_columns(a[k], alter.get(k, set())) if k in alter else a[k]
        if compact(target) != compact(b[k]):
            berbeda.append(k)

    only_schema = sorted(set(a) - set(b))
    only_migration = sorted(set(b) - set(a))

    # Setiap kolom ALTER wajib juga tercantum di schema.sql — kalau tidak, pembaca docs
    # tidak akan pernah tahu kolom itu ada.
    hilang_di_schema: list[str] = []
    for tabel, kolom_set in sorted(alter.items()):
        stmt = a.get(tabel)
        if stmt is None:
            hilang_di_schema.append(f"tabel {tabel} tidak ada di schema.sql")
            continue
        _, cols, _ = split_create_table(stmt)
        ada = {column_name(c) for c in cols}
        for kolom in sorted(kolom_set - ada):
            hilang_di_schema.append(f"{tabel}.{kolom}")

    if only_schema or only_migration or berbeda or hilang_di_schema:
        print("\n✘ skema menyimpang:")
        for k in only_schema:
            print(f"   - hanya di schema.sql : {k}")
        for k in only_migration:
            print(f"   - hanya di migrasi    : {k}")
        for k in hilang_di_schema:
            print(f"   - kolom ALTER tidak ada di schema.sql: {k}")
        for k in berbeda:
            print(f"   - definisi berbeda    : {k}")
            # tunjukkan titik perbedaan pertama agar mudah diperbaiki
            x, y = compact(without_columns(a[k], alter.get(k, set()))), compact(b[k])
            for i, (c1, c2) in enumerate(zip(x, y)):
                if c1 != c2:
                    print(f"       schema : ...{x[max(0, i - 40):i + 60]}...")
                    print(f"       migrasi: ...{y[max(0, i - 40):i + 60]}...")
                    break
        return 1

    print(
        "\n✔ db/schema.sql identik dengan bentuk akhir seluruh migrasi "
        "(struktur, definisi, dan kolom hasil ALTER)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
