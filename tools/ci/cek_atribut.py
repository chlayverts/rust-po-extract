#!/usr/bin/env python3
"""Pastikan **setiap** akar crate di workspace memasang `#![forbid(unsafe_code)]`.

## Mengapa ini ada

Atribut `#![forbid(unsafe_code)]` adalah janji yang bisa diperiksa kompilator: bila suatu hari
ada yang menambahkan `unsafe` (mis. `std::mem::transmute` untuk "menghemat satu salinan", atau
FFI ke pustaka C lewat `-sys`), build gagal — bukan ditangkap saat review yang bisa terlewat.

Dua hal membuat janji itu rapuh tanpa pemeriksa ini:

1. **Atribut itu per-berkas.** `src/lib.rs` dan `src/main.rs` adalah crate berbeda bagi
   kompilator, dan `src/bin/*.rs` juga. Atribut di `lib.rs` **tidak** melindungi biner; kalau
   ada yang menambah `unsafe` di `main.rs`, tidak ada yang berteriak.
2. **Crate baru tidak mewarisi apa pun.** `Cargo.toml` workspace tumbuh, dan crate yang
   ditambahkan belakangan bisa lupa — tanpa gejalanya, karena semuanya tetap hijau.

Pemeriksa ini membaca daftar `members` langsung dari `Cargo.toml` workspace, jadi crate baru
otomatis ikut diperiksa sejak commit pertama, bukan setelah seseorang ingat.

## Batas

Yang diperiksa hanya **ada-tidaknya** atribut di akar target. Ia tidak bisa membuktikan
tidak ada `unsafe` di dalam makro dari crate lain (itu urusan crate tersebut), dan tidak
memeriksa dependensi — `po-core` yang `forbid(unsafe_code)` tetap boleh memakai `serde` yang
punya `unsafe` di dalamnya.

## Pemakaian

    python3 tools/ci/cek_atribut.py
    python3 tools/ci/cek_atribut.py --self-test   # uji pemeriksa dengan workspace palsu

Keluar dengan kode 1 bila ada akar target yang belum memasang atribut.
"""

from __future__ import annotations

import sys
import tempfile
from pathlib import Path

try:  # Python 3.11+
    import tomllib
except ModuleNotFoundError:  # pragma: no cover - lingkungan lama
    tomllib = None  # type: ignore[assignment]

AKAR = Path(__file__).resolve().parents[2]
ATRIBUT = "#![forbid(unsafe_code)]"

# Akar target yang tetap: berkas-berkas ini adalah crate tersendiri bagi `rustc`.
AKAR_TETAP = ("src/lib.rs", "src/main.rs")


def akar_target(crate: Path) -> list[Path]:
    """Semua berkas yang menjadi akar crate di satu direktori crate."""
    hasil = [crate / nama for nama in AKAR_TETAP if (crate / nama).is_file()]
    hasil += sorted((crate / "src" / "bin").glob("*.rs"))
    return hasil


def anggota(akar: Path) -> list[Path]:
    """Direktori crate yang terdaftar di `members` Cargo.toml workspace."""
    assert tomllib is not None
    data = tomllib.loads((akar / "Cargo.toml").read_text(encoding="utf-8"))
    return [akar / m for m in data["workspace"]["members"]]


def periksa(akar: Path) -> tuple[list[str], int]:
    """Kembalikan (masalah, jumlah akar target yang diperiksa)."""
    masalah: list[str] = []
    jumlah = 0
    for crate in anggota(akar):
        berkas = akar_target(crate)
        nama_crate = crate.relative_to(akar).as_posix()
        if not berkas:
            # Crate tanpa lib/main/bin tidak mungkin ada di members; kalau muncul, lebih baik
            # berisik daripada diam-diam melewatkan pemeriksaan.
            masalah.append(f"{nama_crate}: tidak ada src/lib.rs, src/main.rs, atau src/bin/*.rs")
            continue
        for b in berkas:
            jumlah += 1
            isi = b.read_text(encoding="utf-8").splitlines()
            if not any(s.strip() == ATRIBUT for s in isi):
                rel = b.relative_to(akar).as_posix()
                masalah.append(f"{rel}: belum memasang {ATRIBUT}")
    return masalah, jumlah


def _tulis(path: Path, isi: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(isi, encoding="utf-8")


def _cek(nama: str, syarat: bool, detail: str = "") -> None:
    tanda = "✔" if syarat else "✘"
    print(f"  {tanda} {nama}" + (f" — {detail}" if detail and not syarat else ""))
    if not syarat:
        raise SystemExit(1)


def _self_test() -> int:
    """Bangun workspace palsu: yang benar, yang tidak, dan yang setengah benar."""
    with tempfile.TemporaryDirectory() as tmp:
        akar = Path(tmp)
        _tulis(
            akar / "Cargo.toml",
            '[workspace]\nmembers = ["crates/benar", "crates/lupa", "crates/setengah"]\n',
        )
        _tulis(akar / "crates/benar/src/lib.rs", f"{ATRIBUT}\n\npub fn a() {{}}\n")
        _tulis(akar / "crates/benar/src/main.rs", f"{ATRIBUT}\n\nfn main() {{}}\n")
        _tulis(akar / "crates/lupa/src/lib.rs", "pub fn a() {}\n")
        _tulis(akar / "crates/setengah/src/lib.rs", f"{ATRIBUT}\n\npub mod x;\n")
        _tulis(akar / "crates/setengah/src/bin/alat.rs", "fn main() {}\n")

        masalah, jumlah = periksa(akar)
        relatif = [
            m.split(":", 1)[0] for m in masalah
        ]  # path relatif, alasan tidak ikut dibandingkan

        # 2 (benar) + 1 (lupa) + 1 (setengah/lib) + 1 (setengah/bin/alat) = 5
        _cek("semua akar target diperiksa", jumlah == 5, str(jumlah))
        _cek(
            "lib.rs yang lupa ditangkap",
            "crates/lupa/src/lib.rs" in relatif,
            str(relatif),
        )
        _cek(
            "bin/ yang lupa ditangkap (atribut lib tidak melindungi bin)",
            "crates/setengah/src/bin/alat.rs" in relatif,
            str(relatif),
        )
        _cek("crate yang patuh tidak dilaporkan", "crates/benar/src/lib.rs" not in relatif)
        _cek("crate yang patuh (main) tidak dilaporkan", "crates/benar/src/main.rs" not in relatif)
        _cek("jumlah masalah tepat dua", len(masalah) == 2, str(len(masalah)))

    print("\n✔ self-test cek_atribut lulus")
    return 0


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if "--self-test" in argv:
        return _self_test()
    if tomllib is None:  # pragma: no cover
        print("✘ butuh Python 3.11+ (modul tomllib)", file=sys.stderr)
        return 2

    print("Memeriksa #![forbid(unsafe_code)] di setiap akar crate workspace…")
    masalah, jumlah = periksa(AKAR)
    if masalah:
        print(f"\n✘ {len(masalah)} akar crate belum memasang atribut:", file=sys.stderr)
        for m in masalah:
            print(f"  {m}", file=sys.stderr)
        print(
            f"\nTambahkan baris berikut tepat setelah doc-comment paling atas:\n  {ATRIBUT}\n"
            "Alasannya ada di kepala tools/ci/cek_atribut.py.",
            file=sys.stderr,
        )
        return 1
    print(f"✔ {jumlah} akar crate memasang {ATRIBUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
