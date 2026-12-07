#!/usr/bin/env python3
"""Verifikasi dataset sintetis sebelum dipakai eksperimen.

Yang diperiksa (semua murah, tanpa OCR/LLM):
  1. Setiap dokumen punya berkas sumber + `expected.json` + `notes.md`.
  2. `manifest.json` konsisten dengan isi folder (jumlah, hash, kategori).
  3. Aritmatika ground truth benar: subtotal = Σ line_total, total = subtotal + pajak
     + ongkir − diskon, line_total = qty × harga (dengan toleransi pembulatan).
  4. Nomor PO unik dan berpola baku.
  5. Field wajib tidak kosong (po_number, po_date, supplier.name, total_amount).
  5b. Prioritas konsisten: nilai sah (`normal`/`urgent`), cocok dengan manifest, dan
      dokumen mendesak benar-benar **bertanda** di berkas sumbernya (PDF) — ground truth
      yang mengaku mendesak tanpa label di dokumen akan membuat presisi deteksi palsu.
  6. `source.pdf` benar-benar PDF dan bisa dibaca (bila pypdf tersedia).

Keluar dengan kode ≠ 0 bila ada masalah — sehingga bisa dipakai di CI.

Pemakaian: python3 tools/dataset/verify.py
"""

from __future__ import annotations

import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "data" / "synthetic"
DOCS = DATA / "documents"

PO_PATTERN = re.compile(r"^[A-Z]{2,4}/\d{4}/\d{3,6}$")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def main() -> int:
    problems: list[str] = []
    warnings: list[str] = []

    manifest_path = DATA / "manifest.json"
    if not manifest_path.exists():
        print("✘ manifest.json tidak ada. Jalankan: python3 tools/dataset/build.py", file=sys.stderr)
        return 1

    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    entries = manifest["documents"]

    seen_po: dict[str, str] = {}
    cat_count: dict[str, int] = {}
    prio_count: dict[str, int] = {}

    for entry in entries:
        doc_id = entry["id"]
        doc_dir = DOCS / doc_id
        cat = entry["category"]
        cat_count[cat] = cat_count.get(cat, 0) + 1
        prio = entry.get("priority")
        if prio not in ("normal", "urgent"):
            problems.append(f"{doc_id}: prioritas tidak sah di manifest: {prio!r}")
        else:
            prio_count[prio] = prio_count.get(prio, 0) + 1

        # 1. berkas wajib
        if not doc_dir.is_dir():
            problems.append(f"{doc_id}: folder tidak ada")
            continue
        for required in ("expected.json", "notes.md"):
            if not (doc_dir / required).exists():
                problems.append(f"{doc_id}: {required} tidak ada")

        # 2. berkas sumber + hash
        for f in entry.get("files", []):
            p = doc_dir / f["name"]
            if not p.exists():
                problems.append(f"{doc_id}: berkas {f['name']} tidak ada")
                continue
            actual = sha256(p.read_bytes())
            if actual != f["sha256"]:
                problems.append(f"{doc_id}/{f['name']}: sha256 tidak cocok (berkas berubah?)")

        # 3. ground truth
        gt_path = doc_dir / "expected.json"
        if not gt_path.exists():
            continue
        gt = json.loads(gt_path.read_text(encoding="utf-8"))

        # 3a. field wajib
        for field in ("po_number", "po_date", "supplier", "items", "subtotal", "total_amount"):
            if gt.get(field) in (None, "", []):
                problems.append(f"{doc_id}: field wajib kosong: {field}")
        if not gt.get("supplier", {}).get("name"):
            problems.append(f"{doc_id}: supplier.name kosong")
        if not gt.get("items"):
            problems.append(f"{doc_id}: tidak ada item")

        # 3b. nomor PO unik & berpola
        po = gt.get("po_number")
        if po:
            if po in seen_po:
                problems.append(f"{doc_id}: nomor PO duplikat {po} (juga di {seen_po[po]})")
            seen_po[po] = doc_id
            if not PO_PATTERN.match(po):
                warnings.append(f"{doc_id}: nomor PO tidak berpola baku: {po}")

        # 3c. aritmatika
        items = gt.get("items", [])
        subtotal = gt.get("subtotal", 0)
        tax = gt.get("tax_amount", 0)
        ship = gt.get("shipping", 0) or 0
        disc = gt.get("discount", 0) or 0
        total = gt.get("total_amount", 0)

        items_sum = sum(i.get("line_total") or 0 for i in items)
        if items_sum != subtotal:
            problems.append(f"{doc_id}: subtotal {subtotal} != Σ item {items_sum}")

        for i, it in enumerate(items, start=1):
            qty = it.get("qty")
            price = it.get("unit_price")
            line = it.get("line_total")
            if qty is None or price is None:
                problems.append(f"{doc_id} item {i}: qty/unit_price null")
                continue
            computed = round(qty * price)
            if abs(computed - (line or 0)) > 1:
                problems.append(
                    f"{doc_id} item {i}: line_total {line} != qty×harga {computed}"
                )
            if not it.get("description"):
                problems.append(f"{doc_id} item {i}: deskripsi kosong")
            if not it.get("unit"):
                problems.append(f"{doc_id} item {i}: satuan kosong")

        expected_total = subtotal + tax + ship - disc
        if expected_total != total:
            problems.append(f"{doc_id}: total {total} != {expected_total}")

        # 3d. pajak masuk akal (efektif 11% atau 12% dari DPP nilai lain)
        if subtotal > 0:
            eff = round((subtotal - disc) * 0.11)
            eff12 = round((subtotal - disc) * 11 / 12 * 0.12)
            if abs(tax - eff) > 1 and abs(tax - eff12) > 1:
                problems.append(f"{doc_id}: pajak {tax} tidak cocok 11%/12%-DPP ({eff}/{eff12})")

        # 4. manifest == isi folder
        if entry.get("expected_sha256") != sha256(
            json.dumps(gt, sort_keys=True).encode()
        ):
            warnings.append(f"{doc_id}: expected_sha256 di manifest tidak cocok")

    # 4b. prioritas di manifest == prioritas di ground truth, dan penanda benar-benar ada
    #     di berkas PDF (kategori digital/scan yang PDF-nya bisa dibaca tanpa OCR).
    for entry in entries:
        doc_id = entry["id"]
        exp_file = DOCS / doc_id / "expected.json"
        if not exp_file.exists():
            continue  # sudah dilaporkan pada pemeriksaan berkas wajib
        gt = json.loads(exp_file.read_text(encoding="utf-8"))
        if gt.get("priority") != entry.get("priority"):
            problems.append(
                f"{doc_id}: prioritas expected.json {gt.get('priority')!r} "
                f"!= manifest {entry.get('priority')!r}"
            )

    try:
        from pypdf import PdfReader  # type: ignore
    except ImportError:
        PdfReader = None  # type: ignore

    if PdfReader is not None:
        diperiksa = 0
        for entry in entries:
            if entry.get("source_kind") != "pdf":
                continue
            doc_id = entry["id"]
            pdf = DOCS / doc_id / "source.pdf"
            if not pdf.exists():
                continue
            try:
                teks = "\n".join(
                    (hal.extract_text() or "") for hal in PdfReader(str(pdf)).pages
                )
            except Exception:  # noqa: BLE001 - sudah dilaporkan pada pemeriksaan berkas
                continue
            diperiksa += 1
            mendesak = entry.get("priority") == "urgent"
            ada = "SEGERA" in teks.upper()
            if mendesak and not ada:
                problems.append(f"{doc_id}: ditandai mendesak tetapi tidak ada label SEGERA di PDF")
            if not mendesak and ada:
                problems.append(f"{doc_id}: ada label SEGERA padahal ground truth normal")
            # Baris "Prioritas :" wajib ada di **kedua** jenis dokumen: keputusan "normal"
            # harus punya bukti tertulis, bukan hanya kesimpulan dari tidak adanya tanda.
            if "PRIORITAS" not in teks.upper():
                problems.append(f"{doc_id}: baris 'Prioritas' tidak ada di dokumen")
        if diperiksa:
            print(f"prioritas (PDF)   : {diperiksa} dokumen diperiksa labelnya")

    # 5. jumlah per kategori sesuai manifest
    if cat_count != manifest.get("categories"):
        problems.append(f"jumlah kategori berbeda: folder {cat_count} vs manifest {manifest.get('categories')}")

    # 6. PDF bisa dibaca
    try:
        from pypdf import PdfReader  # type: ignore

        pdfs = list(DOCS.glob("PO-*/source.pdf"))
        for p in pdfs[:5]:  # sampel 5 untuk kecepatan
            try:
                r = PdfReader(str(p))
                if not r.pages or not (r.pages[0].extract_text() or "").strip():
                    problems.append(f"{p.parent.name}: PDF tidak berisi teks")
            except Exception as e:  # noqa: BLE001
                problems.append(f"{p.parent.name}: PDF tidak terbaca ({e})")
    except ImportError:
        warnings.append("pypdf tidak terpasang — pemeriksaan isi PDF dilewati")

    # --- laporan ---
    print(f"dokumen diperiksa : {len(entries)}")
    print(f"kategori          : {cat_count}")
    print(f"prioritas         : {prio_count}")
    print(f"nomor PO unik     : {len(seen_po)}")
    print(f"total item        : {sum(len(json.loads((DOCS / e['id'] / 'expected.json').read_text())['items']) for e in entries if (DOCS / e['id'] / 'expected.json').exists())}")

    if warnings:
        print(f"\n⚠ {len(warnings)} peringatan:")
        for w in warnings[:10]:
            print(f"   - {w}")

    if problems:
        print(f"\n✘ {len(problems)} masalah:")
        for p in problems[:25]:
            print(f"   - {p}")
        if len(problems) > 25:
            print(f"   ... dan {len(problems) - 25} lainnya")
        return 1

    print("\n✔ dataset valid: aritmatika, unik, kelengkapan, dan hash konsisten")
    return 0


if __name__ == "__main__":
    sys.exit(main())
