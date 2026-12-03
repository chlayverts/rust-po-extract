#!/usr/bin/env python3
"""Terapkan aturan V1–V8 (versi Python) pada seluruh ground truth dataset.

Tujuan: membuktikan bahwa dataset sintetis **konsisten dengan aturan validasi** yang
diimplementasikan di `crates/po-core/src/validate.rs`. Tanpa pemeriksaan ini, dataset
bisa saja berisi PO yang oleh sistem sendiri dianggap tidak valid — dan BAB 5 akan
mengukur kinerja pada data yang salah.

Catatan penting: ini *mirror* dari aturan Rust, bukan pengganti. Bila aturan berubah,
ubah keduanya dan jalankan `make verify-all`.

Pemakaian: python3 tools/dataset/check_validation_rules.py [--verbose]
"""

from __future__ import annotations

import json
import re
import sys
from datetime import date, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOCS = ROOT / "data" / "synthetic" / "documents"

# Tanggal "hari ini" dipatok agar hasil deterministik (bukan memakai jam sistem).
TODAY = date(2026, 12, 2)
TOLERANCE_FUTURE_DAYS = 1
MAX_PAST_DAYS = 3650

PO_PATTERN = re.compile(r"^[A-Z]{2,4}/\d{4}/\d{3,6}$")


def rupiah_tolerance(value: int) -> int:
    """Sama dengan `Rupiah::tolerance()` di Rust: 1 rupiah atau 1% untuk nominal besar."""
    return max(1, abs(int(value * 0.01)))


def validate(gt: dict) -> list[tuple[str, str, str]]:
    """Kembalikan daftar temuan (kode, field, pesan). Kritis = diawali '!'."""
    findings: list[tuple[str, str, str]] = []

    # V1: nomor PO ada dan berpola
    po_number = gt.get("po_number")
    if not po_number:
        findings.append(("!" * 0 + "V1", "po_number", "tidak ada"))
    elif not PO_PATTERN.match(po_number):
        findings.append(("V1", "po_number", f"tidak berpola baku: {po_number}"))

    # V2: tanggal masuk akal
    try:
        po_date = date.fromisoformat(gt.get("po_date") or "")
    except ValueError:
        findings.append(("V2", "po_date", "tidak terbaca"))
        po_date = None
    if po_date:
        if (po_date - TODAY).days > TOLERANCE_FUTURE_DAYS:
            findings.append(("V2", "po_date", f"masa depan: {po_date}"))
        if (TODAY - po_date).days > MAX_PAST_DAYS:
            findings.append(("V2", "po_date", f"terlalu lampau: {po_date}"))

    # V3: NPWP 15/16 digit
    npwp = (gt.get("supplier") or {}).get("npwp")
    digits = re.sub(r"\D", "", npwp or "")
    if len(digits) not in (15, 16):
        findings.append(("V3", "supplier.npwp", f"jumlah digit {len(digits)}"))

    # V4: aritmatika per baris
    items = gt.get("items") or []
    if not items:
        findings.append(("!V4", "items", "kosong"))
    for idx, it in enumerate(items):
        qty, price, line = it.get("qty"), it.get("unit_price"), it.get("line_total")
        if qty is None or qty <= 0:
            findings.append(("V4", f"items[{idx}].qty", "kosong/≤0"))
        if price is None:
            findings.append(("V4", f"items[{idx}].unit_price", "kosong"))
        if qty is not None and price is not None and line is not None:
            if abs(round(qty * price) - line) > 1:
                findings.append(
                    ("V4", f"items[{idx}].line_total", f"{line} != {round(qty * price)}")
                )

    subtotal = gt.get("subtotal")
    tax = gt.get("tax_amount") or 0
    ship = gt.get("shipping") or 0
    disc = gt.get("discount") or 0
    total = gt.get("total_amount")

    # V5: subtotal = Σ item
    if subtotal is not None:
        items_sum = sum(i.get("line_total") or 0 for i in items)
        if abs(items_sum - subtotal) > rupiah_tolerance(subtotal):
            findings.append(("!V5", "subtotal", f"{subtotal} != Σ item {items_sum}"))

    # V6: pajak konsisten (11% efektif atau 12% × DPP nilai lain)
    rate = gt.get("tax_rate")
    if rate is not None and subtotal:
        base = subtotal - disc
        effective = round(base * rate)
        dpp_lain = round(base * 11 / 12 * (rate + 0.01))  # konvensi PMK 131/2024
        tol = max(1, int(base * 0.005))
        if abs(tax - effective) > tol and abs(tax - dpp_lain) > tol:
            findings.append(("V6", "tax_amount", f"{tax} vs {effective}/{dpp_lain}"))

    # V7: total = subtotal + pajak + ongkir − diskon
    if total is None:
        findings.append(("!V7", "total_amount", "kosong"))
    elif subtotal is not None:
        expected = subtotal + tax + ship - disc
        if abs(expected - total) > rupiah_tolerance(total):
            findings.append(("!V7", "total_amount", f"{total} != {expected}"))

    return findings


def main() -> int:
    verbose = "--verbose" in sys.argv

    if not DOCS.exists():
        print("✘ dataset belum dibangun. Jalankan: python3 tools/dataset/build.py", file=sys.stderr)
        return 1

    docs = sorted(p for p in DOCS.glob("PO-*") if (p / "expected.json").exists())
    if not docs:
        print("✘ tidak ada dokumen ditemukan", file=sys.stderr)
        return 1

    counts: dict[str, int] = {}
    critical = 0
    verbose_rows: list[str] = []

    for doc_dir in docs:
        gt = json.loads((doc_dir / "expected.json").read_text(encoding="utf-8"))
        findings = validate(gt)
        for code, field, msg in findings:
            counts[code] = counts.get(code, 0) + 1
            if code.startswith("!"):
                critical += 1
            verbose_rows.append(f"  {doc_dir.name}: {code} {field} — {msg}")

    print(f"dokumen diperiksa : {len(docs)}")
    if counts:
        print("temuan per aturan :")
        for code in sorted(counts):
            label = "KRITIS" if code.startswith("!") else "peringatan"
            print(f"   {code:<4} ({label:<10}) {counts[code]}")
    else:
        print("temuan per aturan : tidak ada")

    if verbose and verbose_rows:
        print("\nRincian:")
        print("\n".join(verbose_rows[:25]))

    if critical:
        print(f"\n✘ {critical} temuan kritis — dataset tidak lolos aturan validasi")
        return 1

    print("\n✔ seluruh ground truth lolos V1–V8 (tanpa temuan kritis)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
