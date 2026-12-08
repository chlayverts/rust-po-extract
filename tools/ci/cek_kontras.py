#!/usr/bin/env python3
"""Jaga kontras warna teks terhadap latar (WCAG AA: minimal 4,5:1).

## Kenapa ada, padahal sudah ada axe-core

`make a11y` memeriksa halaman yang benar-benar dirender, dan itulah buktinya. Tapi job itu
butuh Chromium, server, dan sekitar lima menit. Pemeriksaan ini berjalan dalam hitungan milidetik
tanpa peramban, sehingga kesalahan kontras tertangkap **sebelum** masuk PR — bukan setelah job
lima menit merah.

## Kenapa daftar pasangan ditulis tangan

Menebak latar efektif sebuah elemen dari CSS (var(), warisan, hover, badge di atas kartu) tidak
bisa dilakukan dengan andal oleh parser sederhana; yang dihasilkan justru keyakinan palsu.
Karena itu daftar ini menyebut pasangan **yang benar-benar dipakai** di antarmuka, dan setiap
warna harus muncul apa adanya di `app.css`. Bila seseorang mengganti warna di CSS, pemeriksaan
ini gagal sampai daftar ini ikut diperbarui — itu memang tujuannya: warna tidak boleh berubah
tanpa seseorang memutuskan apakah kontrasnya masih cukup.
"""

from __future__ import annotations

import sys
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
CSS = AKAR / "crates" / "po-app" / "static" / "app.css"

AMBANG = 4.5  # WCAG 2.1 AA, teks normal

# (keterangan, warna teks, warna latar)
PASANGAN = [
    ("teks utama di permukaan", "#16202c", "#ffffff"),
    ("teks sekunder di permukaan", "#5b6878", "#ffffff"),
    ("teks sekunder di latar halaman", "#5b6878", "#f6f7f9"),
    ("teks samar (.muted) di permukaan", "#66727f", "#ffffff"),
    ("teks samar (.muted) di latar halaman", "#66727f", "#f6f7f9"),
    ("footer di latar halaman", "#66727f", "#f6f7f9"),
    ("tautan/tabel di permukaan", "#1f5f8b", "#ffffff"),
    ("tautan aktif di bilah atas", "#1f5f8b", "#e7eff6"),
    ("badge keyakinan tinggi", "#16794a", "#e3f5ea"),
    ("badge peringatan", "#8a5900", "#fdf1da"),
    ("badge ditolak", "#b02a2a", "#fbe6e6"),
    ("badge netral", "#5b6878", "#eef2f6"),
    ("tombol utama", "#ffffff", "#1f5f8b"),
    ("tombol bahaya", "#ffffff", "#b02a2a"),
    ("penanda prioritas di permukaan", "#8a5900", "#ffffff"),
    ("nilai koreksi (hijau) di permukaan", "#16794a", "#ffffff"),
    ("nilai lama (merah) di permukaan", "#b02a2a", "#ffffff"),
]


def luminans(warna: str) -> float:
    h = warna.lstrip("#")
    if len(h) != 6:
        raise ValueError(f"warna bukan heksadesimal 6 digit: {warna!r}")
    kanal = [int(h[i : i + 2], 16) / 255 for i in (0, 2, 4)]

    def linear(c: float) -> float:
        return c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4

    r, g, b = (linear(c) for c in kanal)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def rasio(teks: str, latar: str) -> float:
    a, b = sorted((luminans(teks), luminans(latar)), reverse=True)
    return (a + 0.05) / (b + 0.05)


def main() -> int:
    if not CSS.exists():
        print(f"✘ {CSS} tidak ada", file=sys.stderr)
        return 2
    isi = CSS.read_text(encoding="utf-8").lower()

    gagal = []
    for keterangan, teks, latar in PASANGAN:
        # Warna harus benar-benar ada di CSS: pemeriksaan tidak boleh menguji warna yang sudah
        # tidak dipakai lagi (hijau palsu) atau warna yang belum pernah dipakai.
        for warna in (teks, latar):
            if warna.lower() not in isi:
                gagal.append(f"{keterangan}: {warna} tidak ditemukan di app.css — perbarui daftar")
        nilai = rasio(teks, latar)
        tanda = "✔" if nilai >= AMBANG else "✘"
        print(f"  {tanda} {nilai:5.2f}:1  {keterangan}  ({teks} / {latar})")
        if nilai < AMBANG:
            gagal.append(f"{keterangan}: {nilai:.2f}:1 < {AMBANG}:1 ({teks} di {latar})")

    if gagal:
        print(f"\n✘ {len(gagal)} masalah kontras:", file=sys.stderr)
        for g in gagal:
            print(f"  {g}", file=sys.stderr)
        return 1

    print(f"\n✔ {len(PASANGAN)} pasangan warna memenuhi WCAG AA ({AMBANG}:1)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
