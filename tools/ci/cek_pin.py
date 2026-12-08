#!/usr/bin/env python3
"""Pastikan setiap `uses:` di workflow menunjuk commit SHA, bukan tag.

Kenapa: tag seperti `actions/checkout@v7` adalah **penunjuk yang bisa dipindahkan** oleh
pemilik repo action. Bila akun itu diambil alih atau tag-nya digeser, workflow kita menjalankan
kode yang berbeda tanpa satu pun baris di repo ini berubah. SHA tidak bisa digeser.

Satu pengecualian disengaja: `dtolnay/rust-toolchain`. Pada action itu **nama ref adalah
datanya** (`@stable`, `@1.83.0`), jadi mem-pin ke SHA akan membuatnya mencoba memasang toolchain
bernama SHA tersebut. Pengecualian ditulis eksplisit di `PENGECUALIAN`, bukan dibiarkan implisit.

Jalankan: python3 tools/ci/cek_pin.py [-v]
Keluar dengan kode 1 bila ada `uses:` yang belum dipin.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
WORKFLOW = sorted((AKAR / ".github" / "workflows").glob("*.yml"))

# Action yang ref-nya bermakna (bukan versi) sehingga sah memakai nama ref.
PENGECUALIAN = {
    "dtolnay/rust-toolchain": "nama ref = channel toolchain yang ingin dipasang (@stable, @1.83.0)",
}

POLA_USES = re.compile(r"^\s*(?:-\s*)?uses:\s*(\S+)\s*(#.*)?$")
SHA40 = re.compile(r"^[0-9a-f]{40}$")


def periksa(verbose: bool) -> list[str]:
    masalah: list[str] = []
    jumlah = 0
    for berkas in WORKFLOW:
        for no, baris in enumerate(berkas.read_text(encoding="utf-8").splitlines(), 1):
            cocok = POLA_USES.match(baris)
            if not cocok:
                continue
            rujukan = cocok.group(1)
            if rujukan.startswith("./"):  # action lokal di repo, tidak perlu pin
                continue
            jumlah += 1
            if "@" not in rujukan:
                masalah.append(f"{berkas.name}:{no} tanpa versi: {rujukan}")
                continue
            repo, ref = rujukan.rsplit("@", 1)
            if repo in PENGECUALIAN:
                if verbose:
                    print(f"  ~ {berkas.name}:{no} {rujukan} (pengecualian: {PENGECUALIAN[repo]})")
                continue
            if SHA40.match(ref):
                if verbose:
                    print(f"  ✔ {berkas.name}:{no} {repo}@{ref[:7]}…")
            else:
                masalah.append(
                    f"{berkas.name}:{no} belum dipin: {rujukan} "
                    f"(ganti dengan {repo}@<sha-40-hex> # {ref})"
                )
    if verbose:
        print(f"  total rujukan action: {jumlah}")
    return masalah


def main() -> int:
    verbose = "-v" in sys.argv or "--verbose" in sys.argv
    print(f"Memeriksa {len(WORKFLOW)} workflow…")
    masalah = periksa(verbose)
    if masalah:
        print(f"\n✘ {len(masalah)} rujukan action belum dipin ke SHA:", file=sys.stderr)
        for m in masalah:
            print(f"  {m}", file=sys.stderr)
        print(
            "\nCara memperbaiki: lihat SHA tag-nya dengan\n"
            "  git ls-remote https://github.com/<owner>/<repo> 'refs/tags/<tag>^{}'\n"
            "lalu tulis `uses: <owner>/<repo>@<sha> # <tag>`.",
            file=sys.stderr,
        )
        return 1
    print("✔ semua rujukan action dipin ke commit SHA (pengecualian: dtolnay/rust-toolchain)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
