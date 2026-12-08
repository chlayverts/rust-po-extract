#!/usr/bin/env python3
"""Hasilkan SBOM CycloneDX 1.5 dari `Cargo.lock` — tanpa toolchain Rust, tanpa jaringan.

Kenapa dari `Cargo.lock`, bukan dari kode: yang ingin dijawab SBOM adalah **"apa yang benar-
benar ikut dibangun"**, dan `Cargo.lock` adalah satu-satunya berkas yang mencatat versi pasti
seluruh dependensi transitif beserta checksum-nya.

Beda dengan job yang sudah ada:

| Alat | Menjawab |
|---|---|
| `cargo audit` (RUSTSEC) | "apakah ada kerentanan yang diketahui?" |
| `cargo deny` | "apakah lisensi & sumbernya sesuai kebijakan?" |
| **SBOM (berkas ini)** | "apa saja isinya, persis, untuk diarsipkan atau diserahkan?" |

Tanpa SBOM, pertanyaan "aplikasi versi 0.1.0 dibangun dari dependensi apa?" hanya bisa dijawab
dengan menjalankan ulang `cargo tree` di mesin yang kira-kira mirip. Dengan SBOM, jawabannya
adalah artefak bertanggal.

Pemakaian:
    python3 tools/ci/sbom.py [-o sbom.cdx.json] [--ringkas]
"""

from __future__ import annotations

import json
import sys
import tomllib
from datetime import datetime, timezone
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
LOCK = AKAR / "Cargo.lock"
ROOT_MANIFEST = AKAR / "Cargo.toml"


def versi_proyek() -> tuple[str, str]:
    """Nama & versi proyek dari `[workspace.package]`."""
    if not ROOT_MANIFEST.exists():
        return ("rust-po-extract", "0.0.0")
    data = tomllib.loads(ROOT_MANIFEST.read_text(encoding="utf-8"))
    paket = data.get("workspace", {}).get("package", {})
    return (str(paket.get("name", "rust-po-extract")), str(paket.get("version", "0.0.0")))


def komponen(paket: dict) -> dict:
    nama = paket["name"]
    versi = paket["version"]
    keluar: dict = {
        "type": "library",
        "name": nama,
        "version": versi,
        "bom-ref": f"pkg:cargo/{nama}@{versi}",
        "purl": f"pkg:cargo/{nama}@{versi}",
    }
    sumber = paket.get("source", "")
    if not sumber:
        # Crate milik workspace ini sendiri: bukan dependensi pihak ketiga.
        keluar["scope"] = "required"
        keluar["properties"] = [{"name": "workspace", "value": "true"}]
    if paket.get("checksum"):
        keluar["hashes"] = [{"alg": "SHA-256", "content": paket["checksum"]}]
    if paket.get("dependencies"):
        keluar["properties"] = keluar.get("properties", []) + [
            {"name": "cargo:dependencies", "value": ", ".join(paket["dependencies"])}
        ]
    return keluar


def bangun() -> dict:
    if not LOCK.exists():
        raise SystemExit(f"✘ {LOCK.relative_to(AKAR)} tidak ada — jalankan `cargo generate-lockfile`.")
    data = tomllib.loads(LOCK.read_text(encoding="utf-8"))
    paket = data.get("package", [])
    if not paket:
        raise SystemExit("✘ Cargo.lock tidak memuat [[package]] sama sekali")

    nama, versi = versi_proyek()
    daftar = sorted((komponen(p) for p in paket), key=lambda k: (k["name"], k["version"]))
    pihak_ketiga = sum(1 for p in paket if p.get("source"))

    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{__import__('uuid').uuid5(__import__('uuid').NAMESPACE_URL, f'{nama}@{versi}').hex}",
        "version": 1,
        "metadata": {
            "timestamp": datetime.now(timezone.utc).replace(microsecond=0).isoformat(),
            "tools": [{"vendor": "rust-po-extract", "name": "tools/ci/sbom.py", "version": "1"}],
            "component": {
                "type": "application",
                "name": nama,
                "version": versi,
                "bom-ref": f"pkg:cargo/{nama}@{versi}",
                "purl": f"pkg:cargo/{nama}@{versi}",
            },
            "properties": [
                {"name": "sumber", "value": "Cargo.lock"},
                {"name": "jumlah-paket", "value": str(len(paket))},
                {"name": "jumlah-pihak-ketiga", "value": str(pihak_ketiga)},
            ],
        },
        "components": daftar,
    }


def main() -> int:
    argumen = sys.argv[1:]
    keluaran = AKAR / "sbom.cdx.json"
    if "-o" in argumen:
        keluaran = Path(argumen[argumen.index("-o") + 1])

    sbom = bangun()
    keluaran.write_text(json.dumps(sbom, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    keterangan = sbom["metadata"]["properties"]
    jumlah = {k["name"]: k["value"] for k in keterangan}
    if "--ringkas" not in argumen:
        print(
            f"✔ SBOM CycloneDX 1.5 → {keluaran.relative_to(AKAR) if keluaran.is_relative_to(AKAR) else keluaran}"
        )
        print(f"  komponen: {len(sbom['components'])} ({jumlah['jumlah-pihak-ketiga']} pihak ketiga)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
