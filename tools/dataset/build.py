#!/usr/bin/env python3
"""Bangun dataset PO sintetis: dokumen (PDF/PNG/JPG) + ground truth + seed SQL.

Deterministik: seed tetap → output identik setiap kali dijalankan, sehingga
eksperimen BAB 5 dapat direproduksi dan hasilnya bisa dibandingkan antar versi prompt.

Pemakaian:
    python3 tools/dataset/build.py                      # 200 dokumen (default)
    python3 tools/dataset/build.py --count 12 --force   # dataset kecil untuk uji cepat
    python3 tools/dataset/build.py --seed 42            # seed berbeda (data baru)

Keluaran:
    data/synthetic/documents/PO-0001/source.pdf
    data/synthetic/documents/PO-0001/expected.json
    data/synthetic/documents/PO-0001/notes.md
    data/synthetic/documents/PO-0001/<gambar>          (untuk kategori foto/rusak)
    data/synthetic/manifest.json
    data/synthetic/seed.sql
"""

from __future__ import annotations

import argparse
import json
import random
import sys
from dataclasses import dataclass
from datetime import date
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import render_po as R  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "data" / "synthetic"

# Komposisi kategori mengikuti docs/06 §1 (proporsi disesuaikan untuk dataset sintetis).
# `variant` = variasi format tanggal/label pajak; `degradation` = perlakuan gambar.
#
# Total 200 dokumen (sebelumnya 54). Alasan menaikkan jumlahnya bukan "biar banyak":
# pada 54 dokumen, satu dokumen menyumbang 1,9 poin persentase pada tingkat dokumen,
# sehingga selisih antar-konfigurasi (baseline vs LLM, ambang 0,80 vs 0,85) berada di
# dalam derau. Proporsi tiap kategori **dipertahankan** dari dataset lama
# (digital 44%, scan 26%, foto 22%, rusak 7%) agar angka baru masih sebanding dengan
# hasil yang sudah dilaporkan di docs/13 — membandingkan dua ukuran dataset sekaligus
# dua konfigurasi tidak bisa ditafsirkan.
# Rincian: 48+24+16 digital (88 = 44%), 32+20 scan (52 = 26%), 28+16 foto (44 = 22%),
# 16 rusak (8%; dibulatkan dari 7%) → 200 dokumen.
CATEGORIES = [
    # (kode, jumlah, sumber berkas, variant, degradasi, keterangan)
    ("digital",   48, "pdf", "clean",   None,     "PDF teks digital, tata letak rapi"),
    ("digital",   24, "pdf", "short",   None,     "PDF digital, tanggal numerik DD/MM/YYYY"),
    ("digital",   16, "pdf", "formal",  None,     "PDF digital, label 'PPN 12% (DPP Nilai Lain)'"),
    ("scan",      32, "png", "clean",   None,     "hasil scan bersih 200 dpi"),
    ("scan",      20, "png", "english", None,     "scan dwibahasa, tanggal format Inggris"),
    ("photo",     28, "jpg", "clean",   "medium", "foto HP: miring, bayangan, blur sedang"),
    ("photo",     16, "jpg", "short",   "high",   "foto HP kualitas rendah"),
    ("broken",    16, "jpg", "clean",   "broken", "dokumen rusak: kontras rendah, terpotong"),
]

# Setiap dokumen ke-N bertanda SEGERA. 1 dari 4 (25%) dipilih, bukan 1 dari 10:
# - cukup banyak untuk mengukur presisi/recall deteksi prioritas sebagai angka, bukan
#   anekdot (pada 200 dokumen itu 50 dokumen mendesak);
# - cukup jarang sehingga dokumen mendesak benar-benar **menonjol** di antrean tinjauan —
#   kalau separuhnya mendesak, prioritas berhenti menjadi informasi.
# Penanda ini sengaja dipasang **setelah** undian lain (supplier, item, ongkir) dan
# tidak bergantung pada kategorinya, sehingga kategori digital/scan/foto/rusak punya
# proporsi dokumen mendesak yang sama.
URGENT_EVERY = 4


def is_urgent_index(idx: int) -> bool:
    """Dokumen ke-`idx` (mulai 1) bertanda mendesak?"""
    return idx % URGENT_EVERY == 0


HARD_NOTES = {
    "digital": "Teks tajam. Kesalahan yang diharapkan: salah pilih baris total (E-AGG).",
    "scan": "Scan bersih. Risiko: pemisah ribuan titik terbaca sebagai karakter.",
    "photo": "Miring + bayangan. Risiko: angka terpotong (E-OCR), kolom bergeser (E-SEG).",
    "broken": "Nyaris tidak terbaca. Yang diuji: sistem gagal dengan pesan jelas, bukan crash.",
}


@dataclass
class Plan:
    code: str
    source_kind: str
    variant: str
    degradation: str | None
    description: str


def build_plan() -> list[Plan]:
    plans: list[Plan] = []
    for code, count, kind, variant, degradation, desc in CATEGORIES:
        for _ in range(count):
            plans.append(Plan(code, kind, variant, degradation, desc))
    return plans


def write_notes(path: Path, plan: Plan, doc: R.PoDocument, doc_id: str) -> None:
    path.write_text(
        f"""# {doc_id}

- **Kategori**: {plan.code}
- **Sumber**: {plan.source_kind.upper()} — {plan.description}
- **Variant format**: `{plan.variant}`
- **Degradasi**: `{plan.degradation or 'none'}`

## Isi dokumen
- Nomor PO: `{doc.po_number}`
- Tanggal: `{doc.po_date.isoformat()}`
- Supplier: {doc.supplier_name} ({doc.supplier_npwp})
- Jumlah item: {len(doc.items)}
- Prioritas: **{R.PRIORITY_LABEL[doc.priority]}** (`{doc.priority}`)
- Subtotal: {doc.subtotal:,} | Pajak: {doc.tax_amount:,} | Total: {doc.total_amount:,}

## Catatan kesulitan (hipotesis sebelum pengujian)
{HARD_NOTES[plan.code]}

{("Dokumen **mendesak**: selain aritmatika, sistem harus menemukan banner SEGERA / baris "
  "Prioritas. Bila tanda ini hilang (kategori foto/rusak), poin yang diuji adalah apakah "
  "sistem memilih 'tidak menyebut' alih-alih menebak 'normal'.")
 if doc.priority == R.PRIORITY_URGENT else
 "Dokumen **normal**: baris 'Prioritas : Normal' tetap tercetak, sehingga keputusan "
 "'tidak mendesak' punya bukti tertulis — bukan hanya kesimpulan dari ketiadaan label."}

## Metadata
- Dokumen **sintetis** — dibuat oleh `tools/dataset/build.py`, bukan transaksi nyata.
- Ground truth dihasilkan dari model data yang sama dengan dokumen, sehingga bebas
  dari kesalahan anotasi manual. Konsekuensinya: kesalahan yang terukur murni berasal
  dari OCR + LLM + normalisasi, bukan dari anotator.
- Untuk uji nyata, ganti/ tambahkan dokumen asli yang dianonimkan (lihat `data/ground_truth/README.md`).
""",
        encoding="utf-8",
    )


def versi_alat() -> dict[str, str]:
    """Versi library yang benar-benar dipakai saat dataset dibangun.

    Alasannya konkret: `tools/requirements.txt` memakai batas bawah (`>=`), jadi
    Pillow/pypdf yang terpasang bergantung pada tanggal `pip install`. Tanpa versi
    yang direkam, pertanyaan "dataset ini dibangun dengan library apa?" tidak bisa
    dijawab — padahal justru itu yang diminta saat hasil BAB 5 dipertanyakan.
    """
    import platform
    from importlib.metadata import PackageNotFoundError, version

    hasil = {"python": platform.python_version()}
    for nama in ("pillow", "pypdf", "reportlab"):
        try:
            hasil[nama] = version(nama)
        except PackageNotFoundError:  # dependensi opsional tidak terpasang
            hasil[nama] = "tidak-terpasang"
    return hasil


def main() -> int:
    ap = argparse.ArgumentParser(description="Bangun dataset PO sintetis")
    ap.add_argument("--count", type=int, default=None, help="batasi jumlah dokumen")
    ap.add_argument("--seed", type=int, default=20261202, help="seed RNG (default 20261202)")
    ap.add_argument("--force", action="store_true", help="timpa dataset yang sudah ada")
    ap.add_argument("--skip-images", action="store_true", help="hanya PDF + ground truth")
    args = ap.parse_args()

    out_root = DATA / "documents"
    manifest_path = DATA / "manifest.json"
    # Dataset dianggap lengkap hanya bila manifest DAN dokumennya ada. Folder sisa
    # (mis. workspace yang ter-reset, atau build yang terhenti di tengah) pernah membuat
    # `make dataset` berhenti dengan pesan "sudah ada" padahal isinya kosong, sehingga
    # `make verify-all` gagal di manifest.json. Cek keduanya, bukan hanya folder.
    existing = len(list(out_root.glob("PO-*"))) if out_root.exists() else 0
    if existing and manifest_path.exists() and not args.force:
        print(
            f"Dataset sudah ada ({existing} dokumen) di {out_root}.\n"
            "Gunakan --force untuk membangun ulang.",
            file=sys.stderr,
        )
        return 1
    if existing and not args.force:
        print(
            f"• folder {out_root.relative_to(ROOT)} ada ({existing} dokumen) tetapi "
            "manifest.json tidak ada — dataset dibangun ulang.",
            file=sys.stderr,
        )

    plans = build_plan()
    if args.count:
        plans = plans[: args.count]

    out_root.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)

    manifest = []
    sql_blocks: list[str] = []

    for idx, plan in enumerate(plans, start=1):
        doc_id = f"PO-{idx:04d}"
        doc_dir = out_root / doc_id
        doc_dir.mkdir(parents=True, exist_ok=True)

        # 1. data PO (kebenaran)
        urgent = is_urgent_index(idx)
        doc_rng = random.Random(args.seed * 1000 + idx)
        # dokumen 'formal' memakai tarif nominal 12% dengan DPP nilai lain -> tax_amount efektif 11%
        tax_rate = 0.11
        doc = R.generate_document(
            doc_rng,
            idx,
            tax_rate=tax_rate,
            with_discount=(idx % 7 == 0),
            with_shipping=(idx % 5 == 0),
            priority=(R.PRIORITY_URGENT if urgent else R.PRIORITY_NORMAL),
        )

        # 2. dokumen (penampakan)
        files: list[dict] = []
        if plan.source_kind == "pdf":
            pdf = R.render_pdf(doc, variant=plan.variant)
            (doc_dir / "source.pdf").write_bytes(pdf)
            files.append({"name": "source.pdf", "sha256": R.sha256_bytes(pdf), "bytes": len(pdf)})
        else:
            if args.skip_images:
                png = R.render_png(doc, variant=plan.variant)
            else:
                png = R.render_png(doc, variant=plan.variant, dpi=200)
            if plan.degradation == "medium":
                img = R.degrade_photo(png, rng=doc_rng, severity="medium")
                name = "source.jpg"
            elif plan.degradation == "high":
                img = R.degrade_photo(png, rng=doc_rng, severity="high")
                name = "source.jpg"
            elif plan.degradation == "broken":
                img = R.degrade_broken(png, rng=doc_rng)
                name = "source.jpg"
            else:
                img = png
                name = "source.png"
            (doc_dir / name).write_bytes(img)
            files.append({"name": name, "sha256": R.sha256_bytes(img), "bytes": len(img)})

        # 3. ground truth + catatan
        gt = doc.to_ground_truth()
        (doc_dir / "expected.json").write_text(
            json.dumps(gt, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        write_notes(doc_dir / "notes.md", plan, doc, doc_id)

        manifest.append(
            {
                "id": doc_id,
                "category": plan.code,
                "priority": doc.priority,
                "source_kind": plan.source_kind,
                "variant": plan.variant,
                "degradation": plan.degradation,
                "files": files,
                "expected_sha256": R.sha256_bytes(
                    json.dumps(gt, sort_keys=True).encode()
                ),
                "ground_truth": gt,
            }
        )
        sql_blocks.append(doc)

    # 4. manifest
    summary: dict[str, int] = {}
    for m in manifest:
        summary[m["category"]] = summary.get(m["category"], 0) + 1

    # Prioritas ikut dirangkum: tanpa angka ini, pembaca laporan tidak bisa tahu berapa
    # dokumen mendesak yang seharusnya terdeteksi (penyebut recall).
    priority_summary: dict[str, int] = {}
    for m in manifest:
        p = m["priority"]
        priority_summary[p] = priority_summary.get(p, 0) + 1

    (DATA / "manifest.json").write_text(
        json.dumps(
            {
                "generator": "tools/dataset/build.py",
                "toolchain": versi_alat(),
                "seed": args.seed,
                "count": len(manifest),
                "categories": summary,
                "priorities": priority_summary,
                "note": "Seluruh dokumen sintetis. Ground truth = model data, bukan hasil OCR.",
                "documents": manifest,
            },
            indent=2,
            ensure_ascii=False,
        )
        + "\n",
        encoding="utf-8",
    )

    # 5. seed SQL (dokumen + items, siap dimuat ke SQLite)
    write_seed_sql(sql_blocks)

    print(f"✔ {len(manifest)} dokumen dibuat di {out_root.relative_to(ROOT)}")
    print(f"  kategori: {summary}")
    print(f"  prioritas: {priority_summary}")
    print(f"  manifest: {(DATA / 'manifest.json').relative_to(ROOT)}")
    print(f"  seed SQL: {(DATA / 'seed.sql').relative_to(ROOT)}")
    return 0


def write_seed_sql(docs: list[R.PoDocument]) -> None:
    """Seed SQL untuk database aplikasi (po_number harus unik)."""
    lines = [
        "-- Seed dataset sintetis (dibuat otomatis oleh tools/dataset/build.py)",
        "-- Dokumen ini fiktif. Jangan dipakai untuk transaksi nyata.",
        "PRAGMA foreign_keys = ON;",
        "",
        "-- Master supplier",
    ]
    for name, npwp, addr, email, phone in R.VENDORS:
        norm = (
            name.lower()
            .replace("pt ", "")
            .replace("cv ", "")
            .replace("ud ", "")
            .strip()
        )
        esc = lambda s: s.replace("'", "''")
        lines.append(
            f"INSERT OR IGNORE INTO suppliers (name, name_norm, npwp, address, email, phone, status)\n"
            f"  VALUES ('{esc(name)}', '{esc(norm)}', '{npwp}', '{esc(addr)}', '{esc(email)}', '{phone}', 'verified');"
        )
    lines.append("")
    lines.append("-- Master pengguna (password contoh: lihat db/seed.sql)")
    lines.append(
        "INSERT OR IGNORE INTO users (email, name, password_hash, role) VALUES\n"
        "  ('staf@example.com', 'Staf Pengadaan', 'PLACEHOLDER_ARGON2', 'staf');"
    )
    lines.append("")

    for doc in docs:
        # Supplier dipilih lewat NPWP (bukan id hardcoded) supaya seed tetap benar
        # meskipun database sudah berisi data lain — mis. setelah `po-app seed`.
        supplier_ref = (
            f"(SELECT id FROM suppliers WHERE npwp = '{doc.supplier_npwp}')"
        )
        lines.append(doc.to_sql(supplier_ref, created_by=1).strip())
        lines.append(
            doc.to_items_sql(f"(SELECT id FROM purchase_orders WHERE po_number = '{doc.po_number}')").strip()
        )
        lines.append("")

    (DATA / "seed.sql").write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    raise SystemExit(main())
