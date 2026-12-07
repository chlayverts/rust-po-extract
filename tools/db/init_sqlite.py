#!/usr/bin/env python3
"""Bangun database SQLite dari skema + seed (jalur Python).

Fungsi skrip ini BUKAN menggantikan `po-app migrate/seed` di Rust, tetapi:
  1. memverifikasi `db/schema.sql` dan `data/synthetic/seed.sql` benar-benar valid,
  2. menyediakan `db/app.db` yang siap dipakai saat demo,
  3. menjalankan pemeriksaan konsistensi (aritmatika PO, status, item).

Karena verifikasi ini berjalan tanpa toolchain Rust, ia juga menjadi jaring pengaman
di lingkungan yang belum punya `cargo`.

Pemakaian:
    python3 tools/db/init_sqlite.py                 # bangun db/app.db
    python3 tools/db/init_sqlite.py --verify-only   # hanya periksa isi
"""

from __future__ import annotations

import argparse
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "db" / "schema.sql"
SEED_APP = ROOT / "db" / "seed.sql"
SEED_SYNTH = ROOT / "data" / "synthetic" / "seed.sql"
DB_PATH = ROOT / "db" / "app.db"


def build(db_path: Path) -> None:
    if db_path.exists():
        db_path.unlink()
    db_path.parent.mkdir(parents=True, exist_ok=True)

    conn = sqlite3.connect(db_path)
    try:
        conn.executescript(SCHEMA.read_text(encoding="utf-8"))
        if SEED_APP.exists():
            conn.executescript(SEED_APP.read_text(encoding="utf-8"))
        if SEED_SYNTH.exists():
            conn.executescript(SEED_SYNTH.read_text(encoding="utf-8"))
        conn.commit()
    finally:
        conn.close()


def verify(db_path: Path) -> int:
    conn = sqlite3.connect(db_path)
    conn.row_factory = sqlite3.Row
    problems: list[str] = []

    tables = [
        "users", "suppliers", "purchase_orders", "po_items",
        "attachments", "extraction_jobs", "extraction_fields", "audit_entries",
    ]
    print(f"{'tabel':<20} {'baris':>8}")
    print("-" * 29)
    for t in tables:
        n = conn.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
        print(f"{t:<20} {n:>8}")

    # --- pemeriksaan aritmatika PO (V5 & V7 pada data tersimpan) ---
    rows = conn.execute("SELECT * FROM purchase_orders").fetchall()
    checked = 0
    for po in rows:
        checked += 1
        items_sum = conn.execute(
            "SELECT COALESCE(SUM(line_total), 0) FROM po_items WHERE po_id = ?", (po["id"],)
        ).fetchone()[0]
        if items_sum != po["subtotal"]:
            problems.append(
                f"{po['po_number']}: subtotal {po['subtotal']} != jumlah item {items_sum}"
            )
        expected = po["subtotal"] + po["tax_amount"] + po["shipping"] - po["discount"]
        if expected != po["total_amount"]:
            problems.append(
                f"{po['po_number']}: total {po['total_amount']} != perhitungan {expected}"
            )

    # --- pemeriksaan status sah ---
    allowed = {"draft", "needs_review", "auto_accepted", "approved", "rejected"}
    for po in rows:
        if po["status"] not in allowed:
            problems.append(f"{po['po_number']}: status tidak sah {po['status']}")

    # --- integritas item: line_no unik per PO & tidak ada PO tanpa item ---
    orphan = conn.execute(
        """SELECT po.po_number FROM purchase_orders po
           WHERE NOT EXISTS (SELECT 1 FROM po_items i WHERE i.po_id = po.id)"""
    ).fetchall()
    for r in orphan:
        problems.append(f"{r['po_number']}: PO tanpa item")

    dup = conn.execute(
        """SELECT po_id, line_no, COUNT(*) c FROM po_items
           GROUP BY po_id, line_no HAVING c > 1"""
    ).fetchall()
    for r in dup:
        problems.append(f"po_id {r['po_id']} line_no {r['line_no']}: duplikat")

    # --- foreign key & integritas ---
    fk = conn.execute("PRAGMA foreign_key_check").fetchall()
    for r in fk:
        problems.append(f"foreign key rusak: {tuple(r)}")
    integrity = conn.execute("PRAGMA integrity_check").fetchone()[0]
    if integrity != "ok":
        problems.append(f"integrity_check: {integrity}")

    print()
    if problems:
        print(f"✘ {len(problems)} masalah ditemukan:")
        for p in problems[:20]:
            print(f"   - {p}")
        if len(problems) > 20:
            print(f"   ... dan {len(problems) - 20} lainnya")
        conn.close()
        return 1

    print(f"✔ skema & data konsisten ({checked} PO diperiksa: subtotal, total, status, item)")
    conn.close()
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="Bangun & verifikasi database SQLite")
    ap.add_argument("--db", default=str(DB_PATH), help="lokasi file database")
    ap.add_argument("--verify-only", action="store_true")
    args = ap.parse_args()

    db_path = Path(args.db)
    if not args.verify_only:
        build(db_path)
        print(f"✔ database dibangun: {db_path.relative_to(ROOT) if db_path.is_relative_to(ROOT) else db_path}")
        # Jujur soal batas jalur ini: skema dibuat langsung dari `db/schema.sql`, sehingga
        # tabel `_sqlx_migrations` tidak ada. Bila berkas ini dipakai untuk MENJALANKAN
        # aplikasi (`po-app serve`/`migrate`), sqlx akan menganggap database masih kosong
        # dan gagal di migrasi 0001 ("table users already exists"). Aplikasi memang
        # memakai jalur migrasi Rust; berkas ini untuk verifikasi & pratinjau.
        print(
            "  catatan: hasil jalur ini untuk verifikasi/pratinjau. Untuk menjalankan "
            "aplikasi,\n"
            "           bangun database lewat migrasi Rust pada berkas kosong: "
            "make db-reset && make migrate"
        )
        print()
    # Tanpa pemeriksaan ini, file DB yang belum ada/kosong berujung pada traceback
    # `sqlite3.OperationalError: no such table: users` — pesannya menyesatkan seolah
    # skema yang salah, padahal DB-nya hanya belum dibangun.
    if not db_path.exists() or db_path.stat().st_size == 0:
        print(
            f"✘ database belum ada/kosong: {db_path}. Jalankan: python3 tools/db/init_sqlite.py",
            file=sys.stderr,
        )
        return 1
    return verify(db_path)


if __name__ == "__main__":
    sys.exit(main())
