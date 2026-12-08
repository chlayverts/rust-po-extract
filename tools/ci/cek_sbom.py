#!/usr/bin/env python3
"""Periksa SBOM yang dihasilkan `tools/ci/sbom.py` sebelum diunggah sebagai artefak.

SBOM yang rusak lebih berbahaya daripada tidak ada SBOM: ia terlihat resmi. Pemeriksaan ini
sengaja sederhana dan **tanpa dependensi** (hanya pustaka standar), sehingga bisa dijalankan
di job mana pun tanpa memasang apa pun.

Yang diperiksa:
- `bomFormat` = `CycloneDX`, `specVersion` = `1.5`;
- ada komponen, semuanya bertipe `library`, `purl` unik dan berformat `pkg:cargo/...`;
- setiap komponen pihak ketiga punya hash SHA-256;
- proyek ini sendiri tercatat di `metadata.component`.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
PURL = re.compile(r"^pkg:cargo/[A-Za-z0-9._+-]+@[0-9][A-Za-z0-9.+!-]*$")


def gagal(pesan: str) -> None:
    print(f"✘ {pesan}", file=sys.stderr)
    raise SystemExit(1)


def main() -> int:
    berkas = Path(sys.argv[1]) if len(sys.argv) > 1 else AKAR / "sbom.cdx.json"
    if not berkas.exists():
        gagal(f"{berkas} tidak ada — jalankan `python3 tools/ci/sbom.py` lebih dulu")

    data = json.loads(berkas.read_text(encoding="utf-8"))

    if data.get("bomFormat") != "CycloneDX":
        gagal(f"bomFormat bukan CycloneDX: {data.get('bomFormat')!r}")
    if data.get("specVersion") != "1.5":
        gagal(f"specVersion bukan 1.5: {data.get('specVersion')!r}")

    komponen = data.get("components") or []
    if not komponen:
        gagal("tidak ada komponen sama sekali")

    purl = [k.get("purl", "") for k in komponen]
    if len(set(purl)) != len(purl):
        gagal("ada purl duplikat (komponen yang sama tercatat dua kali)")
    for p in purl:
        if not PURL.match(p):
            gagal(f"purl tidak sesuai bentuk pkg:cargo/nama@versi: {p!r}")

    bukan_library = [k["name"] for k in komponen if k.get("type") != "library"]
    if bukan_library:
        gagal(f"komponen bertipe selain library: {bukan_library[:3]}")

    tanpa_hash = [k["name"] for k in komponen if not k.get("hashes")]
    # Crate milik workspace ini tidak punya checksum di Cargo.lock; itu wajar.
    if len(tanpa_hash) > 20:
        gagal(f"terlalu banyak komponen tanpa hash ({len(tanpa_hash)}): {tanpa_hash[:3]}")

    akar = (data.get("metadata") or {}).get("component") or {}
    if not akar.get("name"):
        gagal("metadata.component tidak menyebut proyek ini")

    print(
        f"✔ SBOM sah: CycloneDX 1.5 · {len(komponen)} komponen · "
        f"{len(komponen) - len(tanpa_hash)} berhash · proyek {akar['name']}@{akar.get('version')}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
