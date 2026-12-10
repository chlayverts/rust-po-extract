#!/usr/bin/env python3
"""Periksa bahwa *ground truth* layak dipakai untuk eksperimen E1–E4.

## Mengapa ini ada

Angka BAB 5 bergantung sepenuhnya pada `expected.json`. Satu kompromi yang mudah terjadi:
dokumen diisi terburu-buru, `total_amount` ditulis `27500000.0` (float), `po_date` ditulis
`02/11/2026`, atau `line_total` tertinggal sebagai string `"27.500.000"`. Semua itu **JSON
yang sah**, jadi pemeriksaan "bisa di-parse" lolos — lalu skor akurasi turun karena mesin
dianggap salah padahal yang salah adalah jawabannya.

Berkas ini memeriksa hal-hal yang tidak bisa dilihat dari "JSON valid":

| Diperiksa | Kenapa penting |
|---|---|
| berkas wajib (`source.*`, `expected.json`, `notes.md`) | dokumen tanpa sumber tidak bisa diaudit ulang |
| `expected.json` berbentuk `RawExtraction` | field bernama lain akan terbaca `null` dan dihitung salah |
| uang berupa **integer** | float/string membuat perbandingan toleransi Rp 1 tidak bermakna |
| tanggal ISO-8601 | format lain tidak bisa dibandingkan dengan keluaran mesin |
| tidak ada `confidence` | ground truth bukan keluaran sistem (menghindari sirkularitas) |
| `po_number` unik antar dokumen | duplikat mengganggu indeks unik `purchase_orders.po_number` |
| `notes.md` memuat kategori & anotator | tanpa itu, tabel per kategori di BAB 5 tidak bisa dibuat |
| kesiapan E1–E4 | kunci API, dataset sintetis, dan pasangan anotasi |

## Dua mode

    python3 tools/eval/cek_ground_truth.py                  # periksa + kesiapan E1–E4
    python3 tools/eval/cek_ground_truth.py --kesepakatan    # kesepakatan antar-anotator
    python3 tools/eval/cek_ground_truth.py --self-test      # uji pemeriksanya sendiri

Mode `--kesepakatan` menghitung persentase kesepakatan **dan** Cohen's kappa per field, untuk
pasangan `expected.json` + `expected.<inisial>.json` pada folder yang sama — aturan
"5 dokumen dianotasi 2 orang, hitung kesepakatan" di `docs/06` §1.

## Batas

Folder `data/ground_truth/` **tidak** di-commit (berisi dokumen komersial). Karena itu
pemeriksa ini tidak bisa menjadi check wajib di CI: di checkout bersih ia hanya akan
melaporkan "belum ada dokumen", bukan masalah. Yang bisa diuji di CI adalah **pemeriksanya
sendiri** — itulah gunanya `--self-test`.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

AKAR = Path(__file__).resolve().parents[2]
GT = AKAR / "data" / "ground_truth"
SINTETIS = AKAR / "data" / "synthetic" / "documents"

# Field uang wajib integer (rupiah tanpa sen).
FIELD_UANG = ("subtotal", "tax_amount", "shipping", "discount", "total_amount")
FIELD_UANG_ITEM = ("unit_price", "line_total")
FIELD_TANGGAL = ("po_date", "delivery_date")

# Kategori yang dikenal `docs/06` §1 (dipakai untuk tabel per kategori di BAB 5).
KATEGORI_DIKENAL = ("pdf digital", "scan", "foto", "rusak", "aneh", "digital")

POLA_TANGGAL = re.compile(r"^\d{4}-\d{2}-\d{2}$")
POLA_KATEGORI = re.compile(r"^\s*kategori\s*:\s*(.+)$", re.IGNORECASE | re.MULTILINE)
POLA_ANOTATOR = re.compile(r"^\s*anotator\s*:\s*(.+)$", re.IGNORECASE | re.MULTILINE)

# Sasaran yang disebut antrean pekerjaan (`#10`): 30 dokumen nyata.
SASARAN_DOKUMEN = 30
# `docs/06` §1: 70% eksperimen, 30% uji akhir.
SASARAN_HOLDOUT = 0.30


def _integer(nilai: object) -> bool:
    """Angka bulat; `bool` bukan angka di sini (JSON `true` jangan lolos)."""
    return isinstance(nilai, int) and not isinstance(nilai, bool)


def periksa_expected(data: dict, nama: str) -> list[str]:
    """Kembalikan daftar masalah pada satu `expected.json` (kosong = sehat)."""
    masalah: list[str] = []

    if "confidence" in data:
        masalah.append(f"{nama}: memuat 'confidence' — ground truth bukan keluaran sistem")

    for field in FIELD_UANG:
        nilai = data.get(field)
        if nilai is not None and not _integer(nilai):
            masalah.append(f"{nama}: {field} harus integer rupiah, dapat {nilai!r}")

    for field in FIELD_TANGGAL:
        nilai = data.get(field)
        if nilai is not None and not (isinstance(nilai, str) and POLA_TANGGAL.match(nilai)):
            masalah.append(f"{nama}: {field} harus ISO-8601 (YYYY-MM-DD), dapat {nilai!r}")

    nomor = data.get("po_number")
    if nomor is not None and (not isinstance(nomor, str) or not nomor.strip()):
        masalah.append(f"{nama}: po_number harus teks tidak kosong atau null")

    item = data.get("items")
    if item is None:
        masalah.append(f"{nama}: 'items' wajib ada (boleh daftar kosong)")
    elif not isinstance(item, list):
        masalah.append(f"{nama}: items harus daftar")
    else:
        for i, it in enumerate(item):
            if not isinstance(it, dict):
                masalah.append(f"{nama}: items[{i}] harus objek")
                continue
            for field in FIELD_UANG_ITEM:
                nilai = it.get(field)
                if nilai is not None and not _integer(nilai):
                    masalah.append(
                        f"{nama}: items[{i}].{field} harus integer rupiah, dapat {nilai!r}"
                    )
            qty = it.get("qty")
            if qty is not None and not isinstance(qty, (int, float)):
                masalah.append(f"{nama}: items[{i}].qty harus angka, dapat {qty!r}")
    return masalah


def _folder_gt(dasar: Path) -> list[Path]:
    if not dasar.is_dir():
        return []
    return sorted(p for p in dasar.iterdir() if p.is_dir() and not p.name.startswith("."))


def periksa_folder(dasar: Path) -> tuple[list[str], dict]:
    """Periksa semua dokumen; kembalikan (masalah, ringkasan)."""
    masalah: list[str] = []
    ringkas = {
        "dokumen": 0,
        "dengan_expected": 0,
        "dengan_sumber": 0,
        "dengan_notes": 0,
        "per_kategori": {},
        "nomor_po": {},
        "pasangan_anotasi": 0,
    }

    for folder in _folder_gt(dasar):
        ringkas["dokumen"] += 1
        nama = folder.name

        sumber = [p for p in folder.glob("source.*") if p.is_file()]
        if sumber:
            ringkas["dengan_sumber"] += 1
        else:
            masalah.append(f"{nama}: tidak ada sumber (source.pdf/png/jpg)")

        notes = folder / "notes.md"
        if notes.is_file():
            ringkas["dengan_notes"] += 1
            teks = notes.read_text(encoding="utf-8", errors="replace")
            kat = POLA_KATEGORI.search(teks)
            if not kat:
                masalah.append(f"{nama}: notes.md tidak memuat baris 'Kategori :'")
            else:
                nilai = kat.group(1).strip().lower()
                cocok = next((k for k in KATEGORI_DIKENAL if k in nilai), None)
                if cocok is None:
                    masalah.append(
                        f"{nama}: kategori '{kat.group(1).strip()}' tidak dikenal "
                        f"(pilihan: {', '.join(KATEGORI_DIKENAL)})"
                    )
                else:
                    ringkas["per_kategori"][cocok] = ringkas["per_kategori"].get(cocok, 0) + 1
            if not POLA_ANOTATOR.search(teks):
                masalah.append(f"{nama}: notes.md tidak memuat baris 'Anotator :'")
        else:
            masalah.append(f"{nama}: tidak ada notes.md")

        utama = folder / "expected.json"
        if utama.is_file():
            ringkas["dengan_expected"] += 1
            try:
                data = json.loads(utama.read_text(encoding="utf-8"))
            except json.JSONDecodeError as e:
                masalah.append(f"{nama}: expected.json bukan JSON sah ({e})")
                continue
            if not isinstance(data, dict):
                masalah.append(f"{nama}: expected.json harus objek")
                continue
            masalah += periksa_expected(data, f"{nama}/expected.json")
            nomor = data.get("po_number")
            if isinstance(nomor, str) and nomor.strip():
                kunci = nomor.strip().lower()
                if kunci in ringkas["nomor_po"]:
                    masalah.append(
                        f"{nama}: po_number '{nomor}' juga dipakai {ringkas['nomor_po'][kunci]}"
                        " — duplikat mengganggu indeks unik"
                    )
                else:
                    ringkas["nomor_po"][kunci] = nama
        else:
            masalah.append(f"{nama}: tidak ada expected.json")

        if len(_berkas_anotasi(folder)) >= 2:
            ringkas["pasangan_anotasi"] += 1

    return masalah, ringkas


def _berkas_anotasi(folder: Path) -> list[Path]:
    """`expected.json` + `expected.<inisial>.json` di satu folder."""
    return sorted(folder.glob("expected*.json"))


# --------------------------------------------------------------------------- kesepakatan


def _daun(data: dict, awalan: str = "") -> dict[str, object]:
    """Ratakan JSON menjadi {jalur: nilai}; daftar objek dinomori (`items[0].qty`)."""
    hasil: dict[str, object] = {}
    for k, v in data.items():
        jalur = f"{awalan}{k}"
        if isinstance(v, dict):
            hasil.update(_daun(v, f"{jalur}."))
        elif isinstance(v, list):
            for i, it in enumerate(v):
                if isinstance(it, dict):
                    hasil.update(_daun(it, f"{jalur}[{i}]."))
                else:
                    hasil[f"{jalur}[{i}]"] = it
        else:
            hasil[jalur] = v
    return hasil


def kappa(nilai_a: list[object], nilai_b: list[object]) -> float | None:
    """Cohen's kappa untuk dua daftar nilai berpasangan panjang sama.

    `None` bila tidak terdefinisi (tidak ada pasangan, atau kedua anotator memakai satu nilai
    yang sama terus — peluang kesepakatan 1 sehingga pembaginya nol).
    """
    if not nilai_a or len(nilai_a) != len(nilai_b):
        return None
    n = len(nilai_a)
    setuju = sum(1 for a, b in zip(nilai_a, nilai_b) if a == b) / n
    kategori = sorted({repr(a) for a in nilai_a} | {repr(b) for b in nilai_b})
    peluang = 0.0
    for k in kategori:
        pa = sum(1 for a in nilai_a if repr(a) == k) / n
        pb = sum(1 for b in nilai_b if repr(b) == k) / n
        peluang += pa * pb
    if peluang >= 1.0:
        return None
    return (setuju - peluang) / (1.0 - peluang)


def kesepakatan(dasar: Path) -> tuple[list[dict], list[str]]:
    """Bandingkan semua pasangan anotasi per dokumen. Kembalikan (baris, masalah)."""
    baris: list[dict] = []
    masalah: list[str] = []
    for folder in _folder_gt(dasar):
        berkas = _berkas_anotasi(folder)
        if len(berkas) < 2:
            continue
        data = []
        for b in berkas:
            try:
                data.append((b.name, json.loads(b.read_text(encoding="utf-8"))))
            except json.JSONDecodeError as e:
                masalah.append(f"{folder.name}/{b.name}: JSON tidak sah ({e})")
        for i in range(len(data)):
            for j in range(i + 1, len(data)):
                (nama_a, a), (nama_b, b) = data[i], data[j]
                if not isinstance(a, dict) or not isinstance(b, dict):
                    masalah.append(f"{folder.name}: anotasi harus objek JSON")
                    continue
                da, db = _daun(a), _daun(b)
                semua = sorted(set(da) | set(db))
                va = [da.get(k, "<tidak ada>") for k in semua]
                vb = [db.get(k, "<tidak ada>") for k in semua]
                sama = sum(1 for x, y in zip(va, vb) if x == y)
                per_field = []
                for k in semua:
                    if da.get(k) != db.get(k):
                        per_field.append(k)
                baris.append(
                    {
                        "dokumen": folder.name,
                        "a": nama_a,
                        "b": nama_b,
                        "field": len(semua),
                        "sama": sama,
                        "persen": (sama / len(semua) * 100.0) if semua else 0.0,
                        "kappa": kappa(va, vb),
                        "beda": per_field,
                    }
                )
    return baris, masalah


# --------------------------------------------------------------------------- kesiapan E1–E4


def kesiapan(dasar: Path, ringkas: dict) -> list[tuple[bool, str]]:
    """Daftar (siap?, keterangan) untuk menjalankan E1–E4 dengan provider nyata."""
    hasil: list[tuple[bool, str]] = []
    n = ringkas["dengan_expected"]
    hasil.append(
        (
            n >= SASARAN_DOKUMEN,
            f"ground truth: {n}/{SASARAN_DOKUMEN} dokumen punya expected.json",
        )
    )
    hasil.append(
        (
            ringkas["pasangan_anotasi"] >= 5,
            f"kesepakatan antar-anotator: {ringkas['pasangan_anotasi']} dokumen punya ≥2 anotasi "
            f"(docs/06: minimal 5)",
        )
    )
    for var, nama in (("OPENAI_API_KEY", "OpenAI"), ("GEMINI_API_KEY", "Gemini")):
        hasil.append((bool(os.environ.get(var)), f"kunci API {nama} ({var}) tersedia di lingkungan"))
    sintetis = len([p for p in SINTETIS.iterdir() if p.is_dir()]) if SINTETIS.is_dir() else 0
    hasil.append((sintetis > 0, f"dataset sintetis: {sintetis} dokumen (untuk uji jalur tanpa biaya)"))
    return hasil


# --------------------------------------------------------------------------- self-test


def _cek(nama: str, syarat: bool, detail: str = "") -> None:
    tanda = "✔" if syarat else "✘"
    print(f"  {tanda} {nama}" + (f" — {detail}" if detail and not syarat else ""))
    if not syarat:
        raise SystemExit(1)


def _tulis(path: Path, isi: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(isi, encoding="utf-8")


def _self_test() -> int:
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        dasar = Path(tmp) / "ground_truth"
        # Dokumen sehat.
        d1 = dasar / "PO-001"
        _tulis(d1 / "source.pdf", "bukan pdf sungguhan")
        _tulis(
            d1 / "notes.md",
            "Kategori : scan bersih\nAnotator : AB, 2026-11-02\n",
        )
        _tulis(
            d1 / "expected.json",
            json.dumps(
                {
                    "po_number": "PO/2026/001",
                    "po_date": "2026-11-02",
                    "total_amount": 27500000,
                    "items": [{"description": "Kabel", "qty": 100, "unit_price": 275000, "line_total": 27500000}],
                }
            ),
        )
        masalah, ringkas = periksa_folder(dasar)
        _cek("dokumen sehat tidak dilaporkan", masalah == [], str(masalah))
        _cek("dokumen terhitung", ringkas["dokumen"] == 1, str(ringkas))
        _cek("kategori terbaca", ringkas["per_kategori"].get("scan") == 1, str(ringkas["per_kategori"]))

        # Uang sebagai float harus ditolak: JSON sah, tetapi merusak perbandingan toleransi.
        _tulis(
            d1 / "expected.json",
            json.dumps({"po_number": "PO/2026/001", "total_amount": 27500000.0, "items": []}),
        )
        masalah, _ = periksa_folder(dasar)
        _cek(
            "total_amount float ditolak",
            any("total_amount harus integer" in m for m in masalah),
            str(masalah),
        )

        # Tanggal format Indonesia harus ditolak.
        _tulis(
            d1 / "expected.json",
            json.dumps({"po_number": "PO/2026/001", "po_date": "02/11/2026", "items": []}),
        )
        masalah, _ = periksa_folder(dasar)
        _cek("tanggal non-ISO ditolak", any("ISO-8601" in m for m in masalah), str(masalah))

        # `confidence` di ground truth = sirkularitas.
        _tulis(
            d1 / "expected.json",
            json.dumps({"po_number": "PO/2026/001", "confidence": 0.9, "items": []}),
        )
        masalah, _ = periksa_folder(dasar)
        _cek("confidence ditolak", any("confidence" in m for m in masalah), str(masalah))

        # Duplikat nomor PO antar dokumen.
        _tulis(
            d1 / "expected.json",
            json.dumps({"po_number": "PO/2026/001", "items": []}),
        )
        d2 = dasar / "PO-002"
        _tulis(d2 / "source.pdf", "x")
        _tulis(d2 / "notes.md", "Kategori : scan bersih\nAnotator : CD, 2026-11-02\n")
        _tulis(
            d2 / "expected.json",
            json.dumps({"po_number": "po/2026/001", "items": []}),
        )
        masalah, _ = periksa_folder(dasar)
        _cek(
            "po_number duplikat (beda huruf besar) ditolak",
            any("duplikat" in m for m in masalah),
            str(masalah),
        )

        # --- kesepakatan
        _tulis(d1 / "expected.json", json.dumps({"po_number": "A", "total_amount": 1}))
        _tulis(d1 / "expected.kedua.json", json.dumps({"po_number": "A", "total_amount": 1}))
        baris, ms = kesepakatan(dasar)
        _cek("pasangan anotasi terbaca", len(baris) == 1 and not ms, f"{baris} {ms}")
        _cek("kesepakatan penuh = 100%", baris[0]["persen"] == 100.0, str(baris[0]))
        _cek(
            "kappa penuh = 1.0",
            baris[0]["kappa"] == 1.0,
            str(baris[0]["kappa"]),
        )

        _tulis(d1 / "expected.kedua.json", json.dumps({"po_number": "B", "total_amount": 1}))
        baris, _ = kesepakatan(dasar)
        _cek("perbedaan tercatat", baris[0]["beda"] == ["po_number"], str(baris[0]["beda"]))
        _cek("kesepakatan sebagian = 50%", abs(baris[0]["persen"] - 50.0) < 1e-9, str(baris[0]))

    # Kappa yang tidak terdefinisi tidak boleh dianggap "sepakat sempurna".
    _cek("kappa tanpa pasangan = None", kappa([], []) is None)
    _cek(
        "kappa satu nilai konstan = None (pembagi nol)",
        kappa(["x", "x"], ["x", "x"]) is None,
    )
    # Nilai yang diketahui: 2 setuju, 2 tidak setuju → po = 0.5, pe = 0.5 → kappa 0.
    k = kappa(["a", "a", "b", "b"], ["a", "b", "a", "b"])
    _cek("kappa setengah-setuju = 0", k is not None and abs(k) < 1e-9, str(k))

    print("\n✔ self-test cek_ground_truth lulus")
    return 0


# --------------------------------------------------------------------------- main


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if "--self-test" in argv:
        return _self_test()

    if not GT.is_dir() or not _folder_gt(GT):
        print(f"… belum ada dokumen di {GT.relative_to(AKAR)}/ (folder ini tidak di-commit).")
        print("  Ini bukan kegagalan pemeriksa: ground truth memang data lokal.")
        print("  Langkah: lihat data/ground_truth/README.md dan docs/19 §B.")
        return 0

    if "--kesepakatan" in argv:
        baris, masalah = kesepakatan(GT)
        if not baris:
            print("✘ tidak ada dokumen dengan ≥2 anotasi (expected.json + expected.<inisial>.json)")
            print("  docs/06 §1: minimal 5 dokumen dianotasi dua orang.")
            return 1
        print("Dokumen   Pasangan            Field  Sama  Kesepakatan  Kappa")
        for b in baris:
            kap = "—" if b["kappa"] is None else f"{b['kappa']:.3f}"
            print(
                f"{b['dokumen']:<9} {b['a']} vs {b['b']:<12}"
                f"{b['field']:>6} {b['sama']:>5} {b['persen']:>10.1f}%  {kap:>6}"
            )
            if b["beda"]:
                print(f"  ↳ beda: {', '.join(b['beda'][:8])}"
                      + (" …" if len(b["beda"]) > 8 else ""))
        for m in masalah:
            print(f"  ✘ {m}")
        print("\nKesepakatan dihitung pada nilai ternormalasi (angka & teks apa adanya);")
        print("kappa: koreksi kesepakatan karena peluang. ‘—’ = tidak terdefinisi.")
        return 1 if masalah else 0

    masalah, ringkas = periksa_folder(GT)
    print(f"Memeriksa {ringkas['dokumen']} dokumen di {GT.relative_to(AKAR)}/ …")
    print(
        f"  expected.json: {ringkas['dengan_expected']} · sumber: {ringkas['dengan_sumber']}"
        f" · notes.md: {ringkas['dengan_notes']}"
    )
    if ringkas["per_kategori"]:
        per = ", ".join(f"{k}={v}" for k, v in sorted(ringkas["per_kategori"].items()))
        print(f"  kategori: {per}")

    print("\nKesiapan E1–E4 (provider nyata):")
    siap_semua = True
    for siap, teks in kesiapan(GT, ringkas):
        print(f"  {'✔' if siap else '✘'} {teks}")
        siap_semua &= siap
    if siap_semua:
        print("\n  Jalankan (contoh):")
        print("    cargo run -p eval -- --dataset data/ground_truth --provider openai \\")
        print("        --model gpt-4o-mini")
    else:
        print("\n  E1–E4 **belum bisa** dijalankan dengan data/lingkungan ini. Baris ✘ di atas")
        print("  adalah pekerjaan yang tersisa, bukan kegagalan perangkat lunak.")

    if masalah:
        print(f"\n✘ {len(masalah)} masalah pada ground truth:", file=sys.stderr)
        for m in masalah:
            print(f"  {m}", file=sys.stderr)
        return 1

    print("\n✔ ground truth lolos pemeriksaan struktur & skema")
    return 0


if __name__ == "__main__":
    sys.exit(main())
