#!/usr/bin/env python3
"""Periksa angka yang diklaim dokumentasi terhadap kenyataan repo.

Kenapa ada: `README.md` menulis "**408 uji**" sementara `CONTRIBUTING.md` menulis "389 uji
saat ini" — dua kalimat yang saling bertentangan di repo yang sama, dan tidak ada satu pun
pemeriksaan yang berbunyi. Begitu juga "**14 job**", "di 7 crate", dan "ambang **71,5 %**":
semuanya angka yang **bisa** diperiksa mesin, tetapi selama ini hanya dipercaya.

Alat ini memeriksa empat hal, semuanya tanpa jaringan:

- jumlah job di `.github/workflows/ci.yml` ↔ klaim "**N job**" di README;
- jumlah anggota workspace di `Cargo.toml` ↔ klaim "di N crate";
- angka uji di README ↔ angka uji di CONTRIBUTING (dan, bila `--log` diberikan, ↔ jumlah
  `test result: ok. N passed` di log `cargo test` yang sesungguhnya);
- isi `.github/cakupan-minimum` ↔ klaim "ambang **N %**" di README.

Angka yang tidak dapat diverifikasi di sini sengaja **tidak** diklaim dapat diverifikasi:
jumlah check wajib di ruleset hanya terbaca lewat API dan hanya oleh pemilik repo.

Pemakaian:
    python3 tools/ci/cek_angka.py                          # fakta statis saja
    python3 tools/ci/cek_angka.py --log '/tmp/test-*.log'   # + jumlah uji sesungguhnya
    python3 tools/ci/cek_angka.py --self-test
"""

from __future__ import annotations

import argparse
import glob
import re
import sys
import tempfile
from pathlib import Path

README = "README.md"
KONTRIBUSI = "CONTRIBUTING.md"
CI = ".github/workflows/ci.yml"
CAKUPAN = ".github/cakupan-minimum"
CARGO = "Cargo.toml"


class Hasil:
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


# ------------------------------------------------------------------- pembacaan fakta


def jumlah_job_ci(teks: str) -> int | None:
    """Hitung job di `ci.yml` tanpa YAML parser: blok `jobs:` + kunci indentasi dua spasi.

    Menghitung semua `^  kata:` di seluruh berkas salah — `on:` juga berisi kunci dua
    spasi (`push:`, `pull_request:`), dan kesalahan itu pernah membuat angka "14" menjadi
    "15" di dokumen ini.
    """
    baris = teks.splitlines()
    mulai = None
    for i, b in enumerate(baris):
        if re.match(r"^jobs:\s*$", b):
            mulai = i + 1
            break
    if mulai is None:
        return None
    n = 0
    for b in baris[mulai:]:
        if not b.strip() or b.lstrip().startswith("#"):
            continue
        if not b.startswith(" "):
            break  # kembali ke kunci tingkat atas
        if re.match(r"^  [A-Za-z0-9_.-]+:\s*$", b):
            n += 1
    return n


def jumlah_anggota_workspace(teks: str) -> int | None:
    m = re.search(r"^members\s*=\s*\[(.*?)\]", teks, re.M | re.S)
    if not m:
        return None
    return len(re.findall(r'"([^"]+)"', m.group(1)))


def jumlah_uji_dari_log(pola: str) -> int | None:
    """Jumlah `test result: ok. N passed` di seluruh log yang cocok.

    Dijumlah lintas berkas karena `cargo test -p` menulis satu hasil per biner test;
    angka di dokumentasi adalah totalnya.
    """
    berkas = sorted(glob.glob(pola))
    if not berkas:
        return None
    total = 0
    for f in berkas:
        teks = Path(f).read_text(encoding="utf-8", errors="replace")
        total += sum(int(n) for n in re.findall(r"test result: ok\. (\d+) passed", teks))
    return total


def ambang_cakupan(teks: str) -> float | None:
    for b in teks.splitlines():
        if b.strip() and not b.strip().startswith("#"):
            try:
                return float(b.strip())
            except ValueError:
                return None
    return None


# ---------------------------------------------------------------------- pemeriksaan


def periksa(akar: Path, pola_log: str | None) -> Hasil:
    h = Hasil()
    readme = (akar / README).read_text(encoding="utf-8")
    kontribusi = (akar / KONTRIBUSI).read_text(encoding="utf-8")

    # --- jumlah job CI ---------------------------------------------------------------
    job = jumlah_job_ci((akar / CI).read_text(encoding="utf-8"))
    m = re.search(r"\*\*(\d+) job\*\*", readme)
    h.cek("J1", job is not None and m is not None, "klaim jumlah job & blok `jobs:` terbaca")
    if job is not None and m is not None:
        h.cek(
            "J2",
            int(m.group(1)) == job,
            f"README menyebut {m.group(1)} job, `ci.yml` berisi {job} job",
        )

    # --- jumlah crate ----------------------------------------------------------------
    anggota = jumlah_anggota_workspace((akar / CARGO).read_text(encoding="utf-8"))
    m = re.search(r"di (\d+) crate", readme)
    h.cek("K1", anggota is not None and m is not None, "klaim jumlah crate & anggota terdaftar terbaca")
    if anggota is not None and m is not None:
        h.cek(
            "K2",
            int(m.group(1)) == anggota,
            f"README menyebut {m.group(1)} crate, Cargo.toml berisi {anggota} anggota workspace",
        )

    # --- jumlah uji ------------------------------------------------------------------
    di_readme = re.search(r"\*\*(\d+) uji\*\*", readme)
    di_kontribusi = re.search(r"#\s*(\d+) uji", kontribusi)
    h.cek("U1", di_readme is not None, "README menyebut jumlah uji")
    h.cek("U2", di_kontribusi is not None, "CONTRIBUTING menyebut jumlah uji")
    if di_readme and di_kontribusi:
        # Tanpa log pun, dua dokumen yang saling bertentangan sudah merupakan cacat.
        h.cek(
            "U3",
            di_readme.group(1) == di_kontribusi.group(1),
            f"README ({di_readme.group(1)}) dan CONTRIBUTING ({di_kontribusi.group(1)}) "
            "menyebut jumlah uji yang sama",
        )
    if pola_log:
        nyata = jumlah_uji_dari_log(pola_log)
        h.cek("U4", nyata is not None, f"log `cargo test` terbaca dari pola `{pola_log}`")
        if nyata is not None:
            if di_readme:
                h.cek(
                    "U5",
                    int(di_readme.group(1)) == nyata,
                    f"README menyebut {di_readme.group(1)} uji, `cargo test` menjalankan {nyata}",
                )
            if di_kontribusi:
                h.cek(
                    "U6",
                    int(di_kontribusi.group(1)) == nyata,
                    f"CONTRIBUTING menyebut {di_kontribusi.group(1)} uji, `cargo test` "
                    f"menjalankan {nyata}",
                )

    # --- ambang cakupan --------------------------------------------------------------
    ambang = ambang_cakupan((akar / CAKUPAN).read_text(encoding="utf-8"))
    # README menulisnya dengan koma desimal: "ambang **71,5 %**".
    m = re.search(r"ambang \*\*([\d.,]+) %\*\*", readme)
    h.cek("C1", ambang is not None and m is not None, "klaim ambang cakupan terbaca")
    if ambang is not None and m is not None:
        angka = float(m.group(1).replace(",", "."))
        h.cek(
            "C2",
            abs(angka - ambang) < 1e-9,
            f"README menyebut ambang {m.group(1)} %, `cakupan-minimum` berisi {ambang}",
        )
    return h


# ------------------------------------------------------------------------ self-test

README_BAIK = """\
`ci.yml` menjalankan **2 job**: satu, dua.
`cargo test --workspace` | **12 uji** unit & integrasi di 2 crate | ✅
ambang **71,5 %** yang memblokir.
"""

KONTRIBUSI_BAIK = """\
cargo test --workspace              # 12 uji saat ini
"""

CI_BAIK = """\
on:
  push:
    branches: [main]
  pull_request:

jobs:
  satu:
    runs-on: ubuntu-latest
  dua:
    runs-on: ubuntu-latest
"""

CARGO_BAIK = """\
[workspace]
members = ["crates/a", "crates/b"]
"""

CAKUPAN_BAIK = """\
# komentar
71.5
"""

LOG_BAIK = """\
running 7 tests
test result: ok. 7 passed; 0 failed
running 5 tests
test result: ok. 5 passed; 0 failed
"""


def _repo_palsu(akar: Path) -> None:
    (akar / ".github").mkdir(parents=True, exist_ok=True)
    (akar / "README.md").write_text(README_BAIK, encoding="utf-8")
    (akar / "CONTRIBUTING.md").write_text(KONTRIBUSI_BAIK, encoding="utf-8")
    (akar / ".github" / "workflows").mkdir(parents=True, exist_ok=True)
    (akar / ".github" / "workflows" / "ci.yml").write_text(CI_BAIK, encoding="utf-8")
    (akar / ".github" / "cakupan-minimum").write_text(CAKUPAN_BAIK, encoding="utf-8")
    (akar / "Cargo.toml").write_text(CARGO_BAIK, encoding="utf-8")
    (akar / "test-a.log").write_text(LOG_BAIK, encoding="utf-8")


def uji_sendiri() -> int:
    mutasi = [
        ("J2", "README menyebut job lebih banyak", "README.md", "**2 job**", "**3 job**"),
        ("K2", "README menyebut crate lebih sedikit", "README.md", "di 2 crate", "di 3 crate"),
        ("U3", "CONTRIBUTING berbeda dari README", "CONTRIBUTING.md", "# 12 uji", "# 11 uji"),
        ("C2", "ambang cakupan tidak sama", ".github/cakupan-minimum", "71.5", "70.0"),
    ]
    gagal = 0
    with tempfile.TemporaryDirectory() as d:
        akar = Path(d)
        _repo_palsu(akar)
        h = periksa(akar, str(akar / "test-*.log"))
        if h.galat:
            print("\n✘ repo palsu yang seharusnya benar justru gagal:")
            for g in h.galat:
                print("   ", g)
            return 1
        print(f"\n✔ repo palsu yang benar lulus ({h.lulus} pemeriksaan)")

        # Uji jumlah uji terhadap log sungguhan, terpisah karena butuh berkas log.
        with tempfile.TemporaryDirectory() as d0:
            akar0 = Path(d0)
            _repo_palsu(akar0)
            (akar0 / "test-a.log").write_text(
                "test result: ok. 9 passed; 0 failed\n", encoding="utf-8"
            )
            hh = periksa(akar0, str(akar0 / "test-*.log"))
            if any(g.startswith("U5 ") for g in hh.galat):
                print("✔ U5 terdeteksi — README tidak cocok dengan log `cargo test`")
            else:
                gagal += 1
                print("✘ U5 TIDAK terdeteksi — README tidak cocok dengan log")

        for kode, nama, berkas, lama, baru in mutasi:
            with tempfile.TemporaryDirectory() as d2:
                akar2 = Path(d2)
                _repo_palsu(akar2)
                p = akar2 / berkas
                p.write_text(p.read_text(encoding="utf-8").replace(lama, baru, 1), encoding="utf-8")
                hh = periksa(akar2, None)
                if any(g.startswith(kode + " ") for g in hh.galat):
                    print(f"✔ {kode} terdeteksi — {nama}")
                else:
                    gagal += 1
                    print(f"✘ {kode} TIDAK terdeteksi — {nama}")

    if gagal:
        print(f"\n✘ {gagal} mutasi tidak terdeteksi")
        return 1
    print(f"\n✔ self-test lulus ({len(mutasi) + 1} mutasi terdeteksi)")
    return 0


def utama() -> int:
    p = argparse.ArgumentParser(description="Periksa angka klaim dokumentasi")
    p.add_argument("--akar", default=".", help="akar repo (default: direktori sekarang)")
    p.add_argument(
        "--log",
        default=None,
        help="pola glob log `cargo test` (mis. '/tmp/test-*.log') untuk memeriksa jumlah uji",
    )
    p.add_argument("--self-test", action="store_true", help="uji pemeriksa dengan repo palsu")
    a = p.parse_args()
    if a.self_test:
        return uji_sendiri()
    h = periksa(Path(a.akar).resolve(), a.log)
    if h.galat:
        print(f"\n✘ {len(h.galat)} angka di dokumentasi tidak cocok dengan kenyataan")
        return 1
    print(f"\n✔ angka dokumentasi cocok dengan kenyataan ({h.lulus} pemeriksaan)")
    return 0


if __name__ == "__main__":
    sys.exit(utama())
