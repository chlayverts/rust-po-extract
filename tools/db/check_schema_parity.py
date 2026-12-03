#!/usr/bin/env python3
"""Pastikan `db/schema.sql` dan `migrations/0001_init.sql` menghasilkan struktur yang sama.

Dua sumber DDL memang disengaja:
  - `db/schema.sql`   : versi baca-manusia, dipakai di BAB 4 dan untuk membangun DB cepat;
  - `migrations/*.sql`: versi yang dijalankan `sqlx` (produksi).

Risikonya: keduanya bisa menyimpang tanpa disadari, dan aplikasi lalu berjalan di atas
skema yang berbeda dari yang didokumentasikan. Skrip ini menutup celah itu.

Pemakaian: python3 tools/db/check_schema_parity.py
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "db" / "schema.sql"
MIGRATIONS_DIR = ROOT / "migrations"


def migration_paths() -> list[Path]:
    """Semua migrasi, terurut nama (0001, 0002, ...)."""
    return sorted(MIGRATIONS_DIR.glob("*.sql"))


def statements(path: Path) -> dict[str, str]:
    """Petakan nama objek -> pernyataan tanpa spasi.

    Perbedaan spasi (`purchase_orders (id)` vs `purchase_orders(id)`, `('a', 'b')` vs
    `('a','b')`) tidak berpengaruh pada struktur, jadi dibuang sebelum dibandingkan.
    """
    import re

    text = re.sub(r"--[^\n]*", "", path.read_text(encoding="utf-8"))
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
        out[m.group(1)] = re.sub(r"\s+", "", stmt).replace("IFNOTEXISTS", "")
    return out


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

    print(f"objek di schema.sql : {len(a)}")
    print(f"objek di migrasi    : {len(b)} ({', '.join(m.name for m in migrations)})")

    only_schema = sorted(set(a) - set(b))
    only_migration = sorted(set(b) - set(a))
    different = sorted(k for k in set(a) & set(b) if a[k] != b[k])

    if only_schema or only_migration or different:
        print("\n✘ skema menyimpang:")
        for k in only_schema:
            print(f"   - hanya di schema.sql : {k}")
        for k in only_migration:
            print(f"   - hanya di migrasi    : {k}")
        for k in different:
            print(f"   - definisi berbeda    : {k}")
            # tunjukkan titik perbedaan pertama agar mudah diperbaiki
            x, y = a[k], b[k]
            for i, (c1, c2) in enumerate(zip(x, y)):
                if c1 != c2:
                    print(f"       schema : ...{x[max(0, i - 40):i + 60]}...")
                    print(f"       migrasi: ...{y[max(0, i - 40):i + 60]}...")
                    break
        return 1

    print("\n✔ db/schema.sql dan seluruh migrasi identik (struktur & definisi)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
