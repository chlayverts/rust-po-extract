#!/usr/bin/env python3
"""Periksa CSV D4 (SUS & waktu) **sebelum** dihitung.

## Kenapa ada

`make d4-sus` dan `make d4-waktu` menghitung dari `eval/d4/sus.csv` dan `eval/d4/waktu.csv`.
Kesalahan kecil di CSV — satu sel kosong, satu PO hanya diukur pada satu kondisi, nilai `6`
pada skala 1–5 — tidak menggagalkan perhitungan; angkanya hanya keluar **salah**, atau PO itu
dibuang diam-diam dari uji berpasangan. Itu jenis kesalahan terburuk: tidak ada yang merah.

Skrip ini memeriksa bentuknya lebih dulu, dengan pesan yang menunjuk baris dan kolom.

## Yang diperiksa

`sus.csv` (kolom: `responden,q1..q10`, boleh ada kolom catatan)
- tiap `q` bilangan bulat 1–5; sel kosong dilaporkan beserta barisnya
- `responden` tidak kosong dan tidak kembar
- jumlah responden < 5 diperingatkan: interval kepercayaan 95 % menjadi sangat lebar

`waktu.csv` (kolom: `skenario,po,detik,field_dikoreksi`)
- `skenario` hanya `manual` atau `sistem`
- `detik` angka > 0; `field_dikoreksi` bilangan bulat ≥ 0
- **setiap PO muncul di kedua skenario** — tanpa pasangan, Wilcoxon berpasangan tidak bisa jalan
- tidak ada pasangan (skenario, po) yang kembar

## Pemakaian

    python3 tools/eval/cek_d4.py                 # periksa eval/d4/
    python3 tools/eval/cek_d4.py --paparan lain  # folder lain
    python3 tools/eval/cek_d4.py --self-test     # tanpa berkas
"""

from __future__ import annotations

import argparse
import csv
import sys
import tempfile
from collections import Counter
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
KOLOM_Q = [f"q{i}" for i in range(1, 11)]
MIN_RESPONDEN = 5
SKENARIO_SAH = {"manual", "sistem"}


def _baca(path: Path) -> tuple[list[str], list[dict[str, str]]]:
    with path.open(newline="", encoding="utf-8") as f:
        pembaca = csv.DictReader(f)
        judul = pembaca.fieldnames or []
        return judul, [dict(baris) for baris in pembaca]


def periksa_sus(path: Path) -> tuple[list[str], list[str]]:
    """Kembalikan (masalah, catatan)."""
    masalah: list[str] = []
    catatan: list[str] = []
    if not path.exists():
        return [f"{path.name} tidak ada (buat dengan `make d4-contoh`)"], catatan

    judul, baris = _baca(path)
    hilang = [k for k in ["responden", *KOLOM_Q] if k not in judul]
    if hilang:
        return [f"{path.name}: kolom hilang: {', '.join(hilang)} (ada: {', '.join(judul)})"], catatan
    if not baris:
        return [f"{path.name}: tidak ada baris data — templat belum diisi"], catatan

    nama = [b.get("responden", "").strip() for b in baris]
    kembar = [n for n, c in Counter(nama).items() if c > 1 and n]
    if kembar:
        masalah.append(f"{path.name}: responden kembar: {', '.join(sorted(kembar))}")
    for i, n in enumerate(nama, start=2):
        if not n:
            masalah.append(f"{path.name} baris {i}: kolom responden kosong")

    for i, b in enumerate(baris, start=2):
        for k in KOLOM_Q:
            nilai = (b.get(k) or "").strip()
            if not nilai:
                masalah.append(f"{path.name} baris {i}: {k} kosong")
                continue
            try:
                v = float(nilai)
            except ValueError:
                masalah.append(f"{path.name} baris {i}: {k} bukan angka ({nilai!r})")
                continue
            if v != int(v) or not 1 <= v <= 5:
                masalah.append(f"{path.name} baris {i}: {k} = {nilai} (harus bulat 1–5)")

    jumlah = len([n for n in nama if n])
    if jumlah < MIN_RESPONDEN:
        catatan.append(
            f"{path.name}: {jumlah} responden (< {MIN_RESPONDEN}); "
            "interval kepercayaan 95 % akan lebar — sebutkan apa adanya di naskah"
        )
    return masalah, catatan


def periksa_waktu(path: Path) -> tuple[list[str], list[str]]:
    masalah: list[str] = []
    catatan: list[str] = []
    if not path.exists():
        return [f"{path.name} tidak ada (buat dengan `make d4-contoh`)"], catatan

    judul, baris = _baca(path)
    wajib = ["skenario", "po", "detik", "field_dikoreksi"]
    hilang = [k for k in wajib if k not in judul]
    if hilang:
        return [f"{path.name}: kolom hilang: {', '.join(hilang)} (ada: {', '.join(judul)})"], catatan
    if not baris:
        return [f"{path.name}: tidak ada baris data — templat belum diisi"], catatan

    pasangan: Counter[tuple[str, str]] = Counter()
    po_per_skenario: dict[str, set[str]] = {s: set() for s in SKENARIO_SAH}

    for i, b in enumerate(baris, start=2):
        skenario = (b.get("skenario") or "").strip().lower()
        po = (b.get("po") or "").strip()
        if skenario not in SKENARIO_SAH:
            masalah.append(f"{path.name} baris {i}: skenario {skenario!r} (harus manual/sistem)")
            continue
        if not po:
            masalah.append(f"{path.name} baris {i}: kolom po kosong")
            continue
        pasangan[(skenario, po)] += 1
        po_per_skenario[skenario].add(po)

        detik = (b.get("detik") or "").strip()
        if not detik:
            masalah.append(f"{path.name} baris {i}: detik kosong ({skenario} {po})")
        else:
            try:
                d = float(detik)
                if d <= 0:
                    masalah.append(f"{path.name} baris {i}: detik = {detik} (harus > 0)")
            except ValueError:
                masalah.append(f"{path.name} baris {i}: detik bukan angka ({detik!r})")

        koreksi = (b.get("field_dikoreksi") or "").strip()
        if koreksi == "":
            masalah.append(f"{path.name} baris {i}: field_dikoreksi kosong ({skenario} {po})")
        else:
            try:
                k = float(koreksi)
                if k < 0 or k != int(k):
                    masalah.append(
                        f"{path.name} baris {i}: field_dikoreksi = {koreksi} (harus bulat ≥ 0)"
                    )
            except ValueError:
                masalah.append(f"{path.name} baris {i}: field_dikoreksi bukan angka ({koreksi!r})")

    for (skenario, po), n in pasangan.items():
        if n > 1:
            masalah.append(
                f"{path.name}: ({skenario}, {po}) muncul {n} kali — uji berpasangan "
                "mengasumsikan satu pengukuran per pasangan"
            )

    hanya_manual = po_per_skenario["manual"] - po_per_skenario["sistem"]
    hanya_sistem = po_per_skenario["sistem"] - po_per_skenario["manual"]
    if hanya_manual:
        masalah.append(
            f"{path.name}: PO tanpa pengukuran 'sistem': {', '.join(sorted(hanya_manual))} "
            "— tanpa pasangan, PO ini tidak bisa ikut Wilcoxon"
        )
    if hanya_sistem:
        masalah.append(
            f"{path.name}: PO tanpa pengukuran 'manual': {', '.join(sorted(hanya_sistem))}"
        )

    jumlah_po = len(po_per_skenario["manual"] & po_per_skenario["sistem"])
    if jumlah_po and jumlah_po < 10:
        catatan.append(
            f"{path.name}: {jumlah_po} PO berpasangan (< 10); Wilcoxon masih sah, tetapi "
            "daya ujinya rendah — 20–50 PO lebih aman"
        )
    return masalah, catatan


def _self_test() -> int:
    def cek(nama: str, syarat: bool, detail: str = "") -> None:
        tanda = "✔" if syarat else "✘"
        print(f"  {tanda} {nama}" + (f" — {detail}" if detail and not syarat else ""))
        if not syarat:
            raise SystemExit(1)

    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)

        # --- SUS baik
        sus = d / "sus.csv"
        sus.write_text(
            "responden," + ",".join(KOLOM_Q) + "\n"
            + "\n".join(f"R{i}," + ",".join(["4"] * 10) for i in range(1, 7))
            + "\n",
            encoding="utf-8",
        )
        m, c = periksa_sus(sus)
        cek("SUS lengkap tanpa masalah", not m, str(m))
        cek("SUS ≥5 responden tanpa catatan", not c, str(c))

        # --- SUS rusak
        sus2 = d / "sus-rusak.csv"
        sus2.write_text(
            "responden," + ",".join(KOLOM_Q) + "\n"
            "R1,4,4,4,4,4,4,4,4,4,6\n"   # q10 di luar skala
            "R2,4,4,,4,4,4,4,4,4,4\n"    # q3 kosong
            "R1,4,4,4,4,4,4,4,4,4,4\n",  # responden kembar
            encoding="utf-8",
        )
        m2, _ = periksa_sus(sus2)
        teks = " | ".join(m2)
        cek("mendeteksi nilai di luar skala", "harus bulat 1–5" in teks, teks)
        cek("mendeteksi sel kosong", "q3 kosong" in teks, teks)
        cek("mendeteksi responden kembar", "kembar" in teks, teks)

        # --- waktu baik (pasangan lengkap)
        w = d / "waktu.csv"
        w.write_text(
            "skenario,po,detik,field_dikoreksi\n"
            + "".join(f"manual,PO-{i:04d},300,0\n" for i in range(1, 12))
            + "".join(f"sistem,PO-{i:04d},100,1\n" for i in range(1, 12)),
            encoding="utf-8",
        )
        m3, c3 = periksa_waktu(w)
        cek("waktu lengkap tanpa masalah", not m3, str(m3))
        cek("11 PO berpasangan tidak diperingatkan", not c3, str(c3))

        # --- waktu tanpa pasangan
        w2 = d / "waktu-timpang.csv"
        w2.write_text(
            "skenario,po,detik,field_dikoreksi\n"
            "manual,PO-0001,300,0\n"
            "sistem,PO-0001,100,1\n"
            "manual,PO-0002,280,0\n",
            encoding="utf-8",
        )
        m4, _ = periksa_waktu(w2)
        teks4 = " | ".join(m4)
        cek("mendeteksi PO tanpa pasangan", "PO-0002" in teks4 and "tanpa pengukuran" in teks4, teks4)

        # --- waktu salah ketik
        w3 = d / "waktu-typo.csv"
        w3.write_text(
            "skenario,po,detik,field_dikoreksi\n"
            "manual,PO-0001,3o0,0\n"
            "sistem,PO-0001,,1\n"
            "otomatis,PO-0001,100,1\n",
            encoding="utf-8",
        )
        m5, _ = periksa_waktu(w3)
        teks5 = " | ".join(m5)
        cek("mendeteksi detik bukan angka", "bukan angka" in teks5, teks5)
        cek("mendeteksi detik kosong", "detik kosong" in teks5, teks5)
        cek("mendeteksi skenario tak dikenal", "harus manual/sistem" in teks5, teks5)

        # --- berkas tidak ada
        m6, _ = periksa_sus(d / "tidak-ada.csv")
        cek("berkas tidak ada dilaporkan", any("tidak ada" in x for x in m6), str(m6))

    print("\n✔ self-test pemeriksa CSV D4 lulus")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Periksa CSV D4 sebelum dihitung")
    ap.add_argument("--paparan", default="eval/d4", help="folder berisi sus.csv & waktu.csv")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()

    paparan = Path(args.paparan)
    if not paparan.is_absolute():
        paparan = AKAR / paparan

    semua_masalah: list[str] = []
    semua_catatan: list[str] = []
    for fungsi, nama in ((periksa_sus, "sus.csv"), (periksa_waktu, "waktu.csv")):
        masalah, catatan = fungsi(paparan / nama)
        semua_masalah += masalah
        semua_catatan += catatan
        print(f"  {'✔' if not masalah else '✘'} {nama}: {len(masalah)} masalah")

    for c in semua_catatan:
        print(f"  ⚠ {c}")

    if semua_masalah:
        print(f"\n✘ {len(semua_masalah)} masalah pada {paparan}:", file=sys.stderr)
        for m in semua_masalah:
            print(f"  {m}", file=sys.stderr)
        print(
            "\nPerbaiki CSV-nya, lalu jalankan `make d4-sus` dan `make d4-waktu`.",
            file=sys.stderr,
        )
        return 1

    print(f"\n✔ CSV D4 di {paparan} siap dihitung: `make d4-sus` dan `make d4-waktu`")
    return 0


if __name__ == "__main__":
    sys.exit(main())
