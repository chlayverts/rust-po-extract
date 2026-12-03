#!/usr/bin/env python3
"""Ubah keluaran `cargo --message-format=json` menjadi anotasi GitHub Actions.

**Mengapa ada.** Log job GitHub disimpan di blob storage; pada lingkungan tertentu log itu
tidak dapat diunduh, sedangkan anotasi (`::error file=…,line=…::pesan`) terbaca lewat API
dan tampil langsung di baris kode pada halaman commit/PR. Tanpa skrip ini, "CI gagal" hanya
memberi tahu bahwa ada yang salah, bukan **apa** yang salah.

Pemakaian di workflow:

    cargo check --workspace --all-targets --message-format=json 2>/dev/null \\
      | python3 tools/ci/annotate_errors.py --max 20
    # skrip keluar dengan kode 1 bila ada error, sehingga langkah CI ikut gagal

Pemakaian lokal (tanpa anotasi GitHub):

    cargo check --workspace --all-targets --message-format=json | python3 tools/ci/annotate_errors.py --plain
"""

from __future__ import annotations

import argparse
import json
import re
import sys

#: Kode warna ANSI (cargo memakainya bila `CARGO_TERM_COLOR=always`, termasuk saat output
#: dialirkan ke pipe). Tanpa dibuang lebih dulu, baris `\x1b[1merror[E0308]\x1b[0m` tidak
#: cocok dengan pola apa pun — kegagalan build/link jadi tak terlihat sama sekali.
ANSI = re.compile(r"\x1b\[[0-9;]*m")

#: Tingkat keparahan yang dilaporkan. `warning` sengaja tidak dilaporkan sebagai anotasi:
#: satu `unused import` akan menenggelamkan galat tipe yang sebenarnya.
LEVELS = ("error",)


def ambil_diagnostik(stream, max_items: int, levels=LEVELS, plain: bool = False) -> int:
    """Cetak anotasi untuk tiap diagnostik; kembalikan jumlah diagnostik yang dicetak."""
    dicetak = 0
    dilewati = 0

    for baris in stream:
        baris = baris.strip()
        if not baris.startswith("{"):
            continue
        try:
            pesan = json.loads(baris)
        except json.JSONDecodeError:
            continue
        if pesan.get("reason") != "compiler-message":
            continue
        diag = pesan.get("message") or {}
        level = diag.get("level")
        if level not in levels:
            continue

        # Pesan cargo sering multiline ("expected i64, found str"); diratakan agar tiap
        # anotasi tetap satu baris (anotasi GitHub tidak menampilkan newline).
        teks = " ".join((diag.get("message") or "").split())
        kode = (diag.get("code") or {}).get("code") or ""

        # Lokasi: span pertama yang bukan di dalam makro dari crate lain.
        berkas = baris_awal = None
        for span in diag.get("spans") or []:
            if span.get("is_primary"):
                berkas = span.get("file_name")
                baris_awal = span.get("line_start")
                break

        if dicetak >= max_items:
            dilewati += 1
            continue
        dicetak += 1

        if plain:
            lokasi = f"{berkas}:{baris_awal}" if berkas else "(tanpa lokasi)"
            print(f"[{level}] {lokasi} {kode} {teks}")
            continue

        # Format perintah workflow GitHub: escape % \r \n agar satu pesan tetap satu baris.
        aman = teks.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        judul = kode.replace("%", "%25").replace(",", "%2C").replace(":", "%3A")
        if berkas:
            print(f"::error file={berkas},line={baris_awal or 1},title={judul}::{aman}")
        else:
            print(f"::error title={judul}::{aman}")

    if dilewati:
        print(f"::warning::{dilewati} galat lain tidak dianotasi (batas {max_items}). "
              "Lihat log lengkap langkah ini.")
    return dicetak


def ambil_kegagalan_test(stream, max_items: int = 20, plain: bool = False) -> int:
    """Cetak anotasi untuk test yang gagal dari keluaran `cargo test`.

    Keluaran `cargo test` bukan JSON: kegagalan muncul sebagai blok
    `---- nama::test stdout ----` diikuti pesan panic. Tanpa anotasi, kegagalan test hanya
    terlihat sebagai "exit code 101" pada halaman CI (log mentah tidak selalu terunduh).
    """
    dicetak = 0
    nama: str | None = None
    pesan: list[str] = []

    def flush() -> None:
        nonlocal dicetak, nama, pesan
        if nama is None:
            return
        if dicetak >= max_items:
            nama, pesan = None, []
            return
        # Baris pertama yang berguna: biasanya "thread '…' panicked at …" lalu pesan asersi.
        inti = [b.strip() for b in pesan if b.strip()]
        teks = " ".join(inti[:3]) if inti else "(tanpa pesan)"
        dicetak += 1
        if plain:
            print(f"[test gagal] {nama}: {teks}")
        else:
            aman = teks.replace("%", "%25").replace("\r", "").replace("\n", " ")
            print(f"::error title={nama}::test gagal: {aman}")
        nama, pesan = None, []

    for baris in stream:
        b = ANSI.sub("", baris).rstrip("\n")
        # "test result: ok. 303 passed; 0 failed" dicetak sebagai catatan agar jumlah test
        # yang benar-benar berjalan terlihat di ringkasan CI (bukan hanya "hijau").
        if b.startswith("test result:"):
            print(f"::notice::cargo test → {b.trim()}")
        if b.startswith("---- ") and b.endswith(" stdout ----"):
            flush()
            nama = b[len("---- ") : -len(" stdout ----")]
        elif nama is not None and b.startswith("failures:"):
            flush()
        elif nama is not None:
            pesan.append(b)
    flush()
    return dicetak


def _self_test() -> int:
    """Uji tanpa cargo: memastikan galat dilaporkan dan peringatan diabaikan."""
    import io

    contoh = "\n".join(
        [
            '{"reason":"compiler-artifact"}',
            '{"reason":"compiler-message","message":{"level":"warning","message":"unused",'
            '"code":{"code":"unused_imports"},"spans":[]}}',
            '{"reason":"compiler-message","message":{"level":"error","message":"tidak ada\\n'
            'tipe X","code":{"code":"E0412"},"spans":[{"file_name":"a.rs","line_start":7,'
            '"is_primary":true}]}}',
            "bukan json",
            '{"reason":"build-finished","success":false}',
        ]
    )
    out = io.StringIO()
    lama = sys.stdout
    sys.stdout = out
    try:
        n = ambil_diagnostik(io.StringIO(contoh), max_items=5)
    finally:
        sys.stdout = lama
    assert n == 1, f"harus ada 1 galat, dapat {n}"
    teks = out.getvalue()
    assert "a.rs" in teks and "line=7" in teks, teks
    assert "unused" not in teks, "peringatan tidak boleh dianotasi sebagai galat"

    # Batas anotasi harus dilaporkan, bukan memotong diam-diam.
    banyak = "\n".join(
        '{"reason":"compiler-message","message":{"level":"error","message":"e",'
        '"code":{"code":"E1"},"spans":[]}}'
        for _ in range(4)
    )
    out = io.StringIO()
    sys.stdout = out
    try:
        n = ambil_diagnostik(io.StringIO(banyak), max_items=2)
    finally:
        sys.stdout = lama
    assert n == 2, f"harus dibatasi 2, dapat {n}"
    assert "tidak dianotasi" in out.getvalue()

    # Parsing keluaran cargo test: nama test + pesan asersi harus muncul.
    keluaran_test = "\n".join(
        [
            "running 2 tests",
            "test a::ok ... ok",
            "test a::rusak ... FAILED",
            "",
            "failures:",
            "",
            "---- a::rusak stdout ----",
            "thread 'a::rusak' panicked at src/a.rs:10:5:",
            "assertion failed: 1 == 2",
            "",
            "failures:",
            "    a::rusak",
        ]
    )
    out = io.StringIO()
    sys.stdout = out
    try:
        n = ambil_kegagalan_test(io.StringIO(keluaran_test))
    finally:
        sys.stdout = lama
    assert n == 1, f"harus 1 test gagal, dapat {n}"
    teks = out.getvalue()
    assert "a::rusak" in teks and "assertion failed" in teks, teks
    print("✔ self-test lulus (annotate_errors)")
    return 0


def main(argv=None) -> int:
    if "--self-test" in (argv if argv is not None else sys.argv):
        return _self_test()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--max", type=int, default=20, help="jumlah anotasi maksimum (default 20)")
    p.add_argument("--plain", action="store_true", help="cetak teks biasa, bukan anotasi GitHub")
    p.add_argument(
        "--tests",
        action="store_true",
        help="urai keluaran `cargo test` (blok '---- nama stdout ----'), bukan JSON cargo",
    )
    p.add_argument(
        "--ok-exit",
        action="store_true",
        help="selalu keluar 0 (untuk sekadar mencetak, mis. di luar CI)",
    )
    args = p.parse_args(argv)

    if args.tests:
        jumlah = ambil_kegagalan_test(sys.stdin, args.max, plain=args.plain)
        if jumlah == 0:
            print("✔ tidak ada test yang gagal")
            return 0
        print(f"✘ {jumlah} test gagal")
        return 0 if args.ok_exit else 1

    jumlah = ambil_diagnostik(sys.stdin, args.max, plain=args.plain)
    if jumlah == 0:
        print("✔ tidak ada galat kompilasi pada keluaran cargo")
        return 0
    print(f"✘ {jumlah} galat kompilasi")
    return 0 if args.ok_exit else 1


if __name__ == "__main__":
    sys.exit(main())
