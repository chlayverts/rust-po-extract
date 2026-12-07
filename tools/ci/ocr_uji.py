#!/usr/bin/env python3
"""Buat gambar uji OCR berisi teks yang diketahui.

Dipakai workflow `docker-image`: setelah gambar ini dibuat, image produksi harus bisa
membaca "PURCHASE ORDER 12345" dengan Tesseract. Tanpa uji ini, klaim "OCR aktif di
image" hanya bersandar pada `OCR_ENGINE=tesseract` yang terkompilasi — bukan bukti bahwa
`ind.traineddata` dan pustaka native-nya benar-benar bekerja.

Pemakaian: python3 tools/ci/ocr_uji.py /tmp/ocr/uji.png
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

TEKS = "PURCHASE ORDER 12345"


def main() -> int:
    if len(sys.argv) != 2:
        print("pemakaian: ocr_uji.py <path.png>", file=sys.stderr)
        return 2
    out = Path(sys.argv[1])
    out.parent.mkdir(parents=True, exist_ok=True)

    img = Image.new("RGB", (1400, 300), "white")
    d = ImageDraw.Draw(img)
    # `size=` tersedia sejak Pillow 10.1. Font bawaan lama berukuran ~10 px — terlalu
    # kecil untuk dibaca OCR secara andal, sehingga hasil uji bisa gagal karena gambar
    # ujinya, bukan karena image-nya.
    try:
        font = ImageFont.load_default(size=72)
    except TypeError:
        font = ImageFont.load_default()
    d.text((40, 60), TEKS, fill="black", font=font)
    img.save(out)
    print(f"{out} ({out.stat().st_size} byte) — teks: {TEKS}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
