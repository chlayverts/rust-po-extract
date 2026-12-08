#!/usr/bin/env python3
"""Pastikan `api/openapi.yaml` benar-benar menggambarkan rute yang terpasang.

Alasan berkas ini ada: spesifikasi API yang tidak diuji pasti akan menyimpang dari kode.
Dua pemeriksaan dijalankan:

  1. **Validitas** — `openapi-spec-validator` memeriksa struktur spesifikasi.
  2. **Kesesuaian** — setiap rute `/api/*` di `crates/po-app/src/web/mod.rs` harus ada di
     spesifikasi, dan setiap path `/api/*` di spesifikasi harus benar-benar terpasang
     (metode HTTP-nya ikut dibandingkan).

Pemakaian:
    python3 tools/ci/cek_api.py            # ringkas, keluar 1 bila ada masalah
    python3 tools/ci/cek_api.py -v         # tampilkan rute yang cocok
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPEC = ROOT / "api" / "openapi.yaml"
ROUTER = ROOT / "crates" / "po-app" / "src" / "web" / "mod.rs"

# `.route("/api/pos/:id", get(...).post(...))` → path + metode
POLA_RUTE = re.compile(r'\.route\(\s*"(/api/[^"]*)"\s*,\s*([^)]*(?:\)[^)]*)*?)\)\s*\n', re.S)
POLA_METODE = re.compile(r"\b(get|post|put|patch|delete)\s*\(")


def rute_dari_kode() -> dict[str, set[str]]:
    """Kumpulkan {path: {metode}} dari router Axum."""
    if not ROUTER.exists():
        raise SystemExit(f"✘ router tidak ditemukan: {ROUTER}")
    teks = ROUTER.read_text(encoding="utf-8")
    hasil: dict[str, set[str]] = {}

    # Lebih aman dibaca per baris lalu dilanjutkan bila kurung belum seimbang: `.route(`
    # kadang ditulis multi-baris (`/po/:id/document/download`).
    baris = teks.splitlines()
    for i, b in enumerate(baris):
        if ".route(" not in b:
            continue
        potongan = b
        j = i
        while potongan.count("(") > potongan.count(")") and j + 1 < len(baris):
            j += 1
            potongan += "\n" + baris[j]
        cocok = re.search(r'\.route\(\s*"(/api/[^"]*)"', potongan)
        if not cocok:
            continue
        path = cocok.group(1)
        metode = {
            m.group(1).upper()
            for m in POLA_METODE.finditer(potongan)
            # `middleware::from_fn` dsb. tidak memakai nama metode HTTP; pola di atas hanya
            # menangkap get/post/put/patch/delete diikuti "(".
        }
        if metode:
            hasil.setdefault(path, set()).update(metode)
    return hasil


def axum_ke_openapi(path: str) -> str:
    """`/api/pos/:id` → `/api/pos/{id}` (format parameter OpenAPI)."""
    return re.sub(r":([A-Za-z_][A-Za-z0-9_]*)", r"{\1}", path)


def rute_dari_spec() -> tuple[dict[str, set[str]], dict]:
    try:
        import yaml
    except ImportError:
        raise SystemExit("✘ PyYAML belum terpasang: pip install -r tools/requirements.txt")
    if not SPEC.exists():
        raise SystemExit(f"✘ spesifikasi tidak ditemukan: {SPEC}")
    data = yaml.safe_load(SPEC.read_text(encoding="utf-8"))
    hasil: dict[str, set[str]] = {}
    for path, isi in (data.get("paths") or {}).items():
        metode = {m.upper() for m in isi if m.lower() in {"get", "post", "put", "patch", "delete"}}
        if metode:
            hasil[path] = metode
    return hasil, data


def validasi_struktur(data: dict) -> list[str]:
    try:
        from openapi_spec_validator import validate
        from openapi_spec_validator.readers import read_from_filename
    except ImportError:
        return ["openapi-spec-validator belum terpasang (pip install -r tools/requirements.txt)"]

    try:
        spec_dict, _ = read_from_filename(str(SPEC))
        validate(spec_dict)
        return []
    except Exception as e:  # pesan validator panjang; ringkas satu baris
        return [f"spesifikasi tidak sah: {type(e).__name__}: {str(e).splitlines()[0]}"]


def main() -> int:
    ap = argparse.ArgumentParser(description="Validasi kontrak API terhadap router")
    ap.add_argument("-v", "--verbose", action="store_true")
    args = ap.parse_args()

    kode = {axum_ke_openapi(p): m for p, m in rute_dari_kode().items()}
    spec, data = rute_dari_spec()

    masalah: list[str] = validasi_struktur(data)

    hilang_di_spec = sorted(set(kode) - set(spec))
    hilang_di_kode = sorted(set(spec) - set(kode))
    for p in hilang_di_spec:
        masalah.append(f"rute {p} ada di kode tetapi tidak ada di api/openapi.yaml")
    for p in hilang_di_kode:
        masalah.append(f"path {p} ada di api/openapi.yaml tetapi tidak terpasang di router")

    for p in sorted(set(kode) & set(spec)):
        beda = kode[p] ^ spec[p]
        if beda:
            masalah.append(
                f"metode berbeda untuk {p}: kode {sorted(kode[p])} vs spec {sorted(spec[p])}"
            )
        elif args.verbose:
            print(f"  ✔ {p} {{{', '.join(sorted(kode[p]))}}}")

    if masalah:
        print(f"✘ {len(masalah)} masalah pada kontrak API:", file=sys.stderr)
        for m in masalah:
            print(f"   - {m}", file=sys.stderr)
        return 1

    print(f"✔ kontrak API cocok: {len(spec)} path /api/*, spesifikasi sah")
    return 0


if __name__ == "__main__":
    sys.exit(main())
