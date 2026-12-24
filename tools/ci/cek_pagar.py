#!/usr/bin/env python3
"""Periksa pagar kode (```...``` / ~~~...~~~) di dokumentasi Markdown.

Kenapa ada: PR #49 menyisipkan paragraf **di tengah** blok ```` ```bash ```` di
`docs/14-deploy.md`. Jumlah pagar di berkas itu tetap genap, semua tautan tetap benar,
dan tidak ada satu pun pemeriksa yang mengeluh — tetapi isinya berubah arti:
`sudo systemctl reload caddy` menjadi teks biasa, dan paragraf penjelasan menjadi
perintah shell. Kesalahan seperti ini hanya bisa ditemukan dengan membaca dokumen
sambil membandingkannya dengan maksud penulis, kecuali ada alat yang menelusuri
pagarnya. Alat ini yang menelusuri.

Aturannya mengikuti CommonMark, bukan sekadar menghitung jumlah pagar:

1. Pembuka: minimal tiga ``` atau ~~~, boleh berinfo (`bash`, `rust`, ...).
2. Penutup: karakter **sama**, panjang **≥** pembuka, dan **tanpa** info. Karena itu
   pagar pendek di dalam blok ````` ```` ````` adalah isi sah, bukan penutup.
3. Baris berpagar **berinfo** yang muncul di dalam blok tidak menutup apa pun; itu tanda
   "pagar bersarang" — persis kesalahan PR #49.
4. Blok yang belum ditutup saat berkas berakhir adalah galat.

Berkas yang diperiksa diambil dari `git ls-files '*.md'` (dokumen yang benar-benar
di-commit). Di luar repo git — termasuk saat `--self-test` — dipakai pola glob.

Pemakaian:
    python3 tools/ci/cek_pagar.py            # periksa dokumen repo ini
    python3 tools/ci/cek_pagar.py --self-test  # buktikan pemeriksa bisa gagal
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

# Bahasa yang dipakai di dokumentasi repo ini. Daftar ini sengaja eksplisit: salah ketik
# seperti `bashh` membuat penyorotan sintaks hilang tanpa suara, dan itu jenis kesalahan
# yang sama dengan pagar bersarang — kecil, tidak terlihat, dan tidak menggagalkan apa pun.
BAHASA_DIKENAL = {
    "",
    "bash",
    "sh",
    "shell",
    "console",
    "powershell",
    "ps1",
    "batch",
    "cron",
    "dotenv",
    "env",
    "ini",
    "toml",
    "yaml",
    "yml",
    "json",
    "sql",
    "rust",
    "python",
    "py",
    "javascript",
    "js",
    "diff",
    "http",
    "markdown",
    "md",
    "text",
    "txt",
    "mermaid",
    "caddy",
    "nginx",
    "dockerfile",
    "makefile",
    "csv",
}

# ```` `` ```` atau ```` ~~~ ```` dengan indentasi maksimum tiga spasi, plus sisa baris
# (info string untuk pembuka, atau kosong untuk penutup).
PAGAR = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")


class Hasil:
    """Kumpulan keluhan, dengan kode agar mudah dirujuk (dan mudah diuji)."""

    def __init__(self) -> None:
        self.galat: list[str] = []
        self.lulus = 0

    def cek(self, kode: str, syarat: bool, pesan: str) -> bool:
        if syarat:
            self.lulus += 1
            print(f"  ✔ {kode} {pesan}")
        else:
            self.galat.append(f"{kode} {pesan}")
            print(f"  ✘ {kode} {pesan}")
        return syarat


def periksa_berkas(berkas: Path, akar: Path, h: Hasil) -> int:
    """Telusuri satu berkas; kembalikan jumlah blok kode yang ditemukan."""
    nama = berkas.relative_to(akar).as_posix()
    try:
        baris = berkas.read_text(encoding="utf-8").splitlines()
    except UnicodeDecodeError:
        h.cek("D0", False, f"{nama}: bukan teks UTF-8")
        return 0

    terbuka: tuple[str, int, int, str] | None = None  # (karakter, panjang, baris, info)
    blok = 0
    for no, isi in enumerate(baris, 1):
        m = PAGAR.match(isi)
        if not m:
            continue
        pagar, sisa = m.group(1), m.group(2).strip()
        if terbuka is None:
            terbuka = (pagar[0], len(pagar), no, sisa)
            blok += 1
            h.cek("D3", sisa in BAHASA_DIKENAL, f"{nama}:{no} bahasa `{sisa}` dikenal")
            continue
        karakter, panjang, buka_no, _ = terbuka
        # Karakter lain atau pagar lebih pendek **bukan** penutup, melainkan isi sah:
        # dokumen yang mengajarkan ``` di dalam ```` bergantung pada aturan ini. Keduanya
        # dilewati tanpa keluhan; kalau bloknya ternyata tidak pernah tertutup, D1 yang
        # melaporkannya — bukan tebakan di sini.
        if pagar[0] != karakter or len(pagar) < panjang:
            continue
        if sisa:
            # Inilah bentuk PR #49: baris berpagar *berinfo* di dalam blok. Menurut
            # CommonMark ia bukan penutup, jadi blok tetap terbuka dan dokumennya rusak.
            h.cek(
                "D2",
                False,
                f"{nama}:{no} pagar bersarang (`{pagar}{sisa}` di dalam blok yang dibuka "
                f"di baris {buka_no})",
            )
            continue
        terbuka = None

    if terbuka is not None:
        karakter, panjang, buka_no, info = terbuka
        h.cek(
            "D1",
            False,
            f"{nama}:{buka_no} blok `{karakter * panjang}{info}` tidak pernah ditutup",
        )
    return blok


# Yang diperiksa adalah **dokumentasi proyek**, bukan setiap berkas `.md` di mesin ini.
# Direktori bertitik (`.claude/`, `.github/`, `.arena/`) berisi berkas alat dan agen, dan
# isinya bukan dokumen yang dibaca pengguna repo — memeriksanya hanya menghasilkan keluhan
# yang tidak dapat ditindaklanjuti pemilik repo. `data/ground_truth/` adalah data lokal
# (tidak di-commit) yang formatnya milik penguji.
DILEWATI = {"target", "node_modules", "data/ground_truth"}


def _diperiksa(akar: Path, p: Path) -> bool:
    rel = p.relative_to(akar)
    if any(bagian.startswith(".") for bagian in rel.parts):
        return False
    return "/".join(rel.parts) not in DILEWATI


def berkas_markdown(akar: Path) -> list[Path]:
    """Dokumen yang di-commit; jatuh ke glob bila bukan repo git."""
    try:
        keluaran = subprocess.run(
            ["git", "-C", str(akar), "ls-files", "*.md"],
            capture_output=True,
            text=True,
            check=False,
        )
        if keluaran.returncode == 0 and keluaran.stdout.strip():
            hasil = [akar / b for b in keluaran.stdout.splitlines() if b.strip()]
            return sorted(p for p in hasil if p.is_file() and _diperiksa(akar, p))
    except (OSError, subprocess.SubprocessError):
        pass
    kandidat = set(akar.glob("*.md"))
    for pola in ("docs/**/*.md", "tools/**/*.md", "data/**/*.md"):
        kandidat |= set(akar.glob(pola))
    return sorted(p for p in kandidat if p.is_file() and _diperiksa(akar, p))


def periksa(akar: Path) -> Hasil:
    h = Hasil()
    berkas = berkas_markdown(akar)
    h.cek("D0", bool(berkas), f"ada dokumen Markdown untuk diperiksa ({len(berkas)} berkas)")
    total = 0
    for f in berkas:
        total += periksa_berkas(f, akar, h)
    print(f"\n{total} blok kode di {len(berkas)} berkas")
    return h


# --------------------------------------------------------------------- self-test

DOKUMEN_BAIK = """\
# Judul

Teks biasa dengan `kode` sebaris.

```bash
echo "halo"
```

````markdown
Blok empat pagar boleh memuat ``` di dalamnya:
```bash
echo "ini isi, bukan penutup"
```
````

~~~yaml
a: 1
~~~
"""


def _repo_palsu(akar: Path) -> None:
    (akar / "docs").mkdir(parents=True, exist_ok=True)
    (akar / "README.md").write_text(DOKUMEN_BAIK, encoding="utf-8")
    (akar / "docs" / "01-contoh.md").write_text(DOKUMEN_BAIK, encoding="utf-8")


def uji_sendiri() -> int:
    """Bangun dokumen yang diketahui benar, lalu rusak satu hal dan lihat apakah tertangkap."""
    mutasi = [
        (
            "D1",
            "blok tidak ditutup",
            lambda t: t.write_text(
                t.read_text(encoding="utf-8").replace('echo "halo"\n```\n', 'echo "halo"\n'),
                encoding="utf-8",
            ),
        ),
        (
            "D2",
            "pagar bersarang (bentuk PR #49)",
            lambda t: t.write_text(
                t.read_text(encoding="utf-8").replace(
                    'echo "halo"\n```\n',
                    'echo "halo"\n\nTeks yang mestinya di luar blok.\n\n```bash\napt install x\n```\n',
                ),
                encoding="utf-8",
            ),
        ),
        (
            "D3",
            "bahasa salah ketik",
            lambda t: t.write_text(
                t.read_text(encoding="utf-8").replace("```bash", "```bashh", 1),
                encoding="utf-8",
            ),
        ),
        (
            "D1",
            "pagar lupa ditutup di akhir berkas",
            lambda t: t.write_text(t.read_text(encoding="utf-8") + "\n```bash\necho x\n",
                                   encoding="utf-8"),
        ),
    ]

    gagal = 0
    with tempfile.TemporaryDirectory() as d:
        akar = Path(d)
        _repo_palsu(akar)
        h = periksa(akar)
        if h.galat:
            print("\n✘ dokumen yang seharusnya benar justru ditolak:")
            for g in h.galat:
                print("   ", g)
            return 1
        print(f"\n✔ dokumen sehat lulus tanpa keluhan ({h.lulus} pemeriksaan)")

        for kode, nama, rusak in mutasi:
            with tempfile.TemporaryDirectory() as d2:
                akar2 = Path(d2)
                _repo_palsu(akar2)
                rusak(akar2 / "docs" / "01-contoh.md")
                # `git ls-files` tidak berlaku di direktori sementara: pastikan jalur
                # glob juga menemukan berkasnya.
                hh = periksa(akar2)
                ketemu = any(g.startswith(kode + " ") for g in hh.galat)
                if ketemu:
                    print(f"✔ {kode} terdeteksi — {nama}")
                else:
                    gagal += 1
                    print(f"✘ {kode} TIDAK terdeteksi — {nama}")

    if gagal:
        print(f"\n✘ {gagal} mutasi tidak terdeteksi")
        return 1
    print(f"\n✔ self-test lulus ({len(mutasi)} mutasi terdeteksi)")
    return 0


def utama() -> int:
    p = argparse.ArgumentParser(description="Periksa pagar kode Markdown")
    p.add_argument("--akar", default=".", help="akar repo (default: direktori sekarang)")
    p.add_argument("--self-test", action="store_true", help="uji pemeriksa dengan repo palsu")
    a = p.parse_args()
    if a.self_test:
        return uji_sendiri()
    akar = Path(a.akar).resolve()
    h = periksa(akar)
    if h.galat:
        print(f"\n✘ {len(h.galat)} keluhan pagar kode — blok kode yang tidak sehat membuat")
        print("  perintah di dokumen berubah menjadi teks, dan sebaliknya.")
        return 1
    print(f"\n✔ semua pagar kode sehat ({h.lulus} pemeriksaan)")
    return 0


if __name__ == "__main__":
    sys.exit(utama())
