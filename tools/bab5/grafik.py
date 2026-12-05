#!/usr/bin/env python3
"""Buat gambar BAB 5 dari CSV — bukan digambar tangan.

## Mengapa dibangkitkan

Gambar yang digambar tangan akan berbeda dari tabelnya begitu satu angka berubah.
Skrip ini membaca `eval/metrics.csv` (keluaran resmi `cargo run -p eval`) dan
`eval/d4/sus.csv`, lalu menulis PNG ke `docs/bab5/gambar/bab5/`. Bila datanya belum ada,
skrip **tidak** menggambar apa pun — gambar kosong yang terlihat meyakinkan lebih
berbahaya daripada gambar yang tidak ada.

## Gambar yang dibuat

| Kode  | Berkas                | Sumber                    | Perlu apa        |
|-------|-----------------------|---------------------------|------------------|
| g5-1  | `f1-per-field.png`    | `metrics.csv`             | minimal 1 percobaan |
| g5-2  | `perbandingan.png`    | `metrics.csv`             | ≥2 percobaan     |
| g5-4  | `kalibrasi.png`       | `metrics.csv` (confidence)| kolom mean_confidence |
| g5-5  | `sus.png`             | `eval/d4/sus.csv`         | responden nyata  |

g5-3 (CER/WER) tidak dibuat di sini: sumbernya keluaran OCR mentah yang butuh
Tesseract, sehingga angkanya harus datang dari `cargo run -p eval`.

Pemakaian:
    python3 tools/bab5/grafik.py                  # tulis ke docs/bab5/gambar/bab5
    python3 tools/bab5/grafik.py --self-test      # tanpa berkas data
"""

from __future__ import annotations

import argparse
import csv
import json
import sys
from collections import OrderedDict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Warna dipilih agar tetap terbaca saat dicetak hitam-putih (skripsi biasanya dicetak):
# beda kecerahan, bukan hanya beda rona.
BIRU = "#1f6feb"
BIRU_MUDA = "#8ab4f8"
ABU = "#9aa4b2"
MERAH = "#c0392b"
HIJAU = "#1e8449"


def baca_metrics(path: Path, percobaan: str | None = None) -> list[dict]:
    """Baca metrics.csv dan beri label percobaan pada tiap baris.

    Dua bentuk diterima:

    1. **Keluaran biner `eval`** (`eval/metrics.csv`): hanya metrik per field. Tidak ada
       kolom `percobaan`, sehingga labelnya diambil dari kode percobaan (`E0`) atau
       argumen `percobaan` bila diberikan.
    2. **Gabungan** (`docs/bab5/metrics.csv`): kolom `percobaan` sudah ada.

    Kolom yang benar-benar wajib adalah metriknya (`field`, `n`, `tp`, `fp`, `fn`). Dulu
    `percobaan` ikut diwajibkan, sehingga bentuk biner — bentuk yang justru dipakai angka
    resmi pertama — ditolak.
    """
    if not path.exists():
        return []
    with path.open(encoding="utf-8", newline="") as f:
        baris = list(csv.DictReader(f))
    if not baris:
        return []

    wajib = {"field", "n", "tp", "fp", "fn"}
    if not wajib.issubset(baris[0].keys()):
        hilang = wajib - set(baris[0].keys())
        raise SystemExit(f"✘ {path} kehilangan kolom: {', '.join(sorted(hilang))}")

    if "percobaan" not in baris[0] or not baris[0].get("percobaan"):
        label = percobaan or "E0"
        for b in baris:
            b["percobaan"] = label
    return baris


def baca_sus(path: Path) -> list[dict]:
    """Baca sus.csv: satu baris per responden dengan kolom q1..q10 (skala 1–5)."""
    if not path.exists():
        return []
    with path.open(encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


def skor_sus(jawaban: list[int]) -> float:
    """Hitung skor SUS dari 10 jawaban skala 1–5.

    Aturan asli (Brooke, 1996): item **ganjil** (1,3,5,7,9) menyumbang `jawaban − 1`;
    item **genap** (2,4,6,8,10) menyumbang `5 − jawaban`. Jumlahnya dikali 2,5 sehingga
    rentangnya 0–100. Fungsi ini dipisah agar bisa diuji tanpa matplotlib.
    """
    if len(jawaban) != 10:
        raise ValueError(f"SUS butuh tepat 10 jawaban, dapat {len(jawaban)}")
    total = 0
    for i, nilai in enumerate(jawaban, start=1):
        if not 1 <= nilai <= 5:
            raise ValueError(f"jawaban ke-{i} di luar skala 1–5: {nilai}")
        total += (nilai - 1) if i % 2 == 1 else (5 - nilai)
    return total * 2.5


def f1_dari(n: int, tp: int, fp: int, fn: int) -> float:
    """F1 dari confusion matrix; 0 bila tidak ada satu pun positif (bukan NaN)."""
    presisi = tp / (tp + fp) if (tp + fp) else 0.0
    recall = tp / (tp + fn) if (tp + fn) else 0.0
    return 2 * presisi * recall / (presisi + recall) if (presisi + recall) else 0.0


def ringkas_per_field(baris: list[dict], percobaan: str) -> list[tuple[str, float, int]]:
    """Gabungkan baris percobaan terpilih menjadi (field, f1, n) terurut menaik.

    Diurutkan dari F1 terendah: pembaca melihat masalah lebih dulu, bukan pujian.
    """
    kumpulan: "OrderedDict[str, list[int]]" = OrderedDict()
    for b in baris:
        if b.get("percobaan") != percobaan:
            continue
        try:
            tp, fp, fn = int(b["tp"]), int(b["fp"]), int(b["fn"])
            n = int(b["n"])
        except (KeyError, ValueError):
            continue
        slot = kumpulan.setdefault(b["field"], [0, 0, 0, 0])
        slot[0] += tp
        slot[1] += fp
        slot[2] += fn
        slot[3] += n
    hasil = [(f, f1_dari(v[3], v[0], v[1], v[2]), v[3]) for f, v in kumpulan.items()]
    return sorted(hasil, key=lambda x: (x[1], x[0]))


def daftar_percobaan(baris: list[dict]) -> list[str]:
    """Label percobaan unik, urut kemunculan (manifest sudah terurut waktu)."""
    urut: list[str] = []
    for b in baris:
        k = b.get("percobaan", "")
        if k and k not in urut:
            urut.append(k)
    return urut


# ---------------------------------------------------------------------------
# Menggambar
# ---------------------------------------------------------------------------


def gambar_f1_per_field(baris, percobaan: str, keluar: Path) -> bool:
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    data = ringkas_per_field(baris, percobaan)
    if not data:
        return False
    # `barh` menggambar dari bawah ke atas; balik urutannya supaya F1 **terendah**
    # berada di paling atas. Itu yang pertama dibaca orang, dan itu yang perlu dibahas.
    data = list(reversed(data))

    nama = [d[0] for d in data]
    nilai = [d[1] for d in data]
    fig, ax = plt.subplots(figsize=(7.2, max(3.0, 0.42 * len(nama) + 1.2)))
    # Warna berbeda untuk field di bawah 0,95: itulah yang perlu dibahas di teks.
    warna = [HIJAU if v >= 0.95 else (MERAH if v < 0.85 else "#d68910") for v in nilai]
    ax.barh(nama, nilai, color=warna, height=0.62)
    for i, (v, n) in enumerate(zip(nilai, [d[2] for d in data])):
        ax.text(min(v + 0.01, 1.02), i, f"{v:.3f}  (n={n})", va="center", fontsize=8)
    ax.set_xlim(0, 1.15)
    ax.set_xlabel("F1")
    ax.set_title(f"F1 per field — {percobaan}", fontsize=10, loc="left")
    ax.axvline(1.0, color=ABU, lw=0.8, ls=":")
    ax.grid(axis="x", color="#e6e9ee", lw=0.7)
    ax.set_axisbelow(True)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    fig.tight_layout()
    keluar.mkdir(parents=True, exist_ok=True)
    fig.savefig(keluar / "f1-per-field.png", dpi=200)
    plt.close(fig)
    return True


def batang_perbandingan(label: list[str], nilai: list[float], keluar: Path) -> bool:
    """Gambar batang mikro F1 untuk ≥2 percobaan. Satu tempat, dua sumber data.

    Sumbernya bisa `metrics.csv` gabungan (≥2 percobaan) atau
    `experiments/comparison.csv`; bentuk gambarnya tidak boleh berbeda hanya karena
    datanya datang dari berkas lain.
    """
    if len(label) < 2:
        # Satu percobaan tidak punya "perbandingan". Menggambar batang tunggal yang
        # diberi judul "perbandingan" akan menyesatkan pembaca.
        return False
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    fig, ax = plt.subplots(figsize=(7.2, 3.4))
    posisi = range(len(label))
    ax.bar(posisi, nilai, color=[BIRU_MUDA if v < max(nilai) else BIRU for v in nilai], width=0.55)
    for i, v in enumerate(nilai):
        ax.text(i, v + 0.015, f"{v:.3f}", ha="center", fontsize=8)
    ax.set_xticks(list(posisi))
    ax.set_xticklabels(
        [t if len(t) <= 40 else t[:37] + "…" for t in label], fontsize=7, rotation=12, ha="right"
    )
    ax.set_ylim(0, 1.15)
    ax.set_ylabel("Mikro F1")
    ax.set_title("Perbandingan percobaan (mikro F1)", fontsize=10, loc="left")
    ax.grid(axis="y", color="#e6e9ee", lw=0.7)
    ax.set_axisbelow(True)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    fig.tight_layout()
    keluar.mkdir(parents=True, exist_ok=True)
    fig.savefig(keluar / "perbandingan.png", dpi=200)
    plt.close(fig)
    return True


def mikro_per_percobaan(baris: list[dict]) -> tuple[list[str], list[float]]:
    """Mikro F1 per percobaan dari `metrics.csv` gabungan (dihitung dari TP/FP/FN)."""
    label = daftar_percobaan(baris)
    nilai = []
    for p in label:
        tp = fp = fn = 0
        for b in baris:
            if b.get("percobaan") != p:
                continue
            try:
                tp += int(b["tp"])
                fp += int(b["fp"])
                fn += int(b["fn"])
            except (KeyError, ValueError):
                continue
        nilai.append(f1_dari(tp + fp + fn, tp, fp, fn))
    return label, nilai


def gambar_perbandingan(baris, keluar: Path) -> bool:
    """Batang perbandingan dari `metrics.csv` gabungan (butuh ≥2 percobaan)."""
    label, nilai = mikro_per_percobaan(baris)
    return batang_perbandingan(label, nilai, keluar)


def gambar_sus(responden: list[dict], keluar: Path) -> bool:
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    skor = []
    for r in responden:
        try:
            jawaban = [int(float(r[f"q{i}"])) for i in range(1, 11)]
        except (KeyError, ValueError):
            continue
        skor.append(skor_sus(jawaban))
    if not skor:
        return False

    fig, ax = plt.subplots(figsize=(7.2, 3.4))
    ax.bar(range(1, len(skor) + 1), skor, color=BIRU_MUDA, width=0.6)
    rata = sum(skor) / len(skor)
    # Garis ambang **70** adalah konvensi yang banyak dipakai (Sauro & Lewis), bukan
    # angka ajaib: di bawahnya sering disebut "marginal". Sebutkan ini di teks.
    ax.axhline(70, color=MERAH, lw=1.2, ls="--")
    ax.text(len(skor) + 0.4, 70, " ambang 70", color=MERAH, va="center", fontsize=8)
    ax.axhline(rata, color=HIJAU, lw=1.2, ls="-")
    ax.text(len(skor) + 0.4, rata, f" rata-rata {rata:.1f}", color=HIJAU, va="center", fontsize=8)
    ax.set_xlabel("Responden")
    ax.set_ylabel("Skor SUS")
    ax.set_ylim(0, 100)
    ax.set_title(f"Skor SUS per responden (n={len(skor)})", fontsize=10, loc="left")
    ax.grid(axis="y", color="#e6e9ee", lw=0.7)
    ax.set_axisbelow(True)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    fig.tight_layout()
    keluar.mkdir(parents=True, exist_ok=True)
    fig.savefig(keluar / "sus.png", dpi=200)
    plt.close(fig)
    return True


# ---------------------------------------------------------------------------
# Alur utama
# ---------------------------------------------------------------------------


def _manifests(sumber: Path) -> list[tuple[str, dict]]:
    """Semua `experiments/*/manifest.json` yang terbaca, urut nama folder.

    Satu pembaca untuk seluruh skrip: `label_percobaan` dan `label_untuk_metrik` dulu
    masing-masing mengulang `iterdir` + `json.loads` + `try/except` yang sama.
    """
    folder = sumber / "experiments"
    if not folder.is_dir():
        return []
    hasil: list[tuple[str, dict]] = []
    for p in sorted(folder.iterdir()):
        man = p / "manifest.json"
        if not man.exists():
            continue
        try:
            m = json.loads(man.read_text(encoding="utf-8"))
        except (json.JSONDecodeError, OSError):
            continue
        hasil.append((p.name, m))
    return hasil


def label_percobaan(sumber: Path) -> dict[str, str]:
    """Peta label percobaan untuk sumbu/judul grafik, dari `manifest.json`.

    Label diambil dari field `label` manifest (mis. "baseline provider=mock,
    prompt=v2, masukan=auto"), bukan nama folder — nama folder panjang dan
    memenuhi judul gambar.

    Kuncinya **kode** percobaan (`E0`, `E6`), karena satu folder `experiments/`
    bisa berisi beberapa percobaan. Kembalian kosong berarti manifest belum ada;
    pemanggil memakai kode percobaan apa adanya.
    """
    peta: dict[str, str] = {}
    for _nama, m in _manifests(sumber):
        kode = str(m.get("code") or "")
        label = str(m.get("label") or "")
        # `experiments()` menulis manifest E6 tanpa F1; labelnya tetap dipakai
        # supaya sumbu grafik perbandingan terbaca sebagai nama percobaan.
        if kode and label:
            peta[kode] = label
    return peta


def baca_perbandingan(path: Path) -> list[dict]:
    """Baca `eval/experiments/comparison.csv` (dibuat `eval compare`).

    Tanpa berkas ini, `perbandingan.png` hanya bisa digambar bila `metrics.csv`
    memuat ≥2 percobaan — padahal keluaran biner `eval` selalu satu percobaan.
    Angkanya di sini datang dari tabel yang sama dengan `comparison.md`.
    """
    if not path.exists():
        return []
    with path.open(encoding="utf-8", newline="") as f:
        return [b for b in csv.DictReader(f) if b.get("percobaan")]


def nilai_perbandingan_csv(baris_csv: list[dict]) -> tuple[list[str], list[float]]:
    """(label, mikro F1) dari `comparison.csv`.

    Baris tanpa angka dilewati, bukan diisi 0,0: nilai yang tidak terbaca harus
    terlihat sebagai baris yang hilang, bukan sebagai percobaan yang gagal total.
    """
    label: list[str] = []
    nilai: list[float] = []
    for b in baris_csv:
        try:
            v = float(b["mikro_f1"])
        except (KeyError, ValueError):
            continue
        label.append(str(b.get("percobaan") or b.get("kode") or "?"))
        nilai.append(v)
    return label, nilai


def label_untuk_metrik(sumber: Path) -> str | None:
    """Label percobaan yang menghasilkan **isi** `metrics.csv` di `sumber`.

    Biner `eval` menulis metrik per field ke `sumber/metrics.csv` (di luar folder
    percobaan) dan menaruh konfigurasinya di manifest. Percobaan yang bukan `run`
    (E5/E6) menulis manifest tanpa metrik per field, jadi labelnya tidak boleh dipakai
    sebagai judul grafik F1 — dulu grafik baseline berjudul "kalibrasi" karena itu.

    Kriteria: ambil manifest dengan `started_at` terbaru **di antara** yang punya
    `result.f1_micro` dan tidak berkode E6 (mode `calibrate`). Versi sebelumnya mencari
    berkas `metrics.csv` di dalam folder percobaan — berkas itu tidak pernah ada, jadi
    fungsinya selalu mengembalikan `None` dan pemanggil jatuh ke label apa pun yang
    kebetulan pertama.
    """
    kandidat = [
        m
        for _nama, m in _manifests(sumber)
        if isinstance(m.get("result", {}).get("f1_micro"), (int, float))
        and (m.get("config", {}).get("mode") != "calibrate")
    ]
    if not kandidat:
        return None
    kandidat.sort(key=lambda m: str(m.get("started_at", "")))
    label = kandidat[-1].get("label")
    return str(label) if label else None


def bangun(sumber: Path, keluar: Path, sus: Path, hanya: str | None = None) -> int:
    peta = label_percobaan(sumber)
    # Satu folder `experiments/` bisa berisi lebih dari satu percobaan. `metrics.csv`
    # hanya memuat metrik percobaan yang terakhir di `run`/`compare`, sehingga
    # labelnya harus dipilih dari percobaan **bermetrik**, bukan yang terakhir dibuat:
    # kalau tidak, grafik F1 bisa berjudul "kalibrasi" padahal isinya baseline.
    baris = baca_metrics(
        sumber / "metrics.csv",
        percobaan=hanya or label_untuk_metrik(sumber) or (next(iter(peta.values()), None)),
    )
    responden = baca_sus(sus)

    if not baris and not responden:
        print("⚠ belum ada data: eval/metrics.csv dan eval/d4/sus.csv sama-sama kosong.")
        print("  Jalankan dulu `make eval-mock` (atau `cargo run -p eval`), lalu:")
        print("  make d4-contoh  → isi eval/d4/sus.csv dari responden nyata")
        return 1

    dibuat: list[str] = []
    percobaan = daftar_percobaan(baris)
    if percobaan:
        # Grafik per field memakai percobaan yang benar-benar punya metrik, bukan
        # label "terakhir" — `metrics.csv` hanya memuat satu percobaan.
        utama = hanya or label_untuk_metrik(sumber) or percobaan[-1]
        if gambar_f1_per_field(baris, utama, keluar):
            dibuat.append(f"f1-per-field.png (percobaan {utama})")
        if gambar_perbandingan(baris, keluar):
            dibuat.append("perbandingan.png")
        else:
            # Cadangan: `comparison.csv` dari `eval compare` (keluaran biner hanya
            # memuat satu percobaan, jadi `metrics.csv` tak pernah punya ≥2 baris).
            label, nilai = nilai_perbandingan_csv(
                baca_perbandingan(sumber / "experiments" / "comparison.csv")
            )
            if batang_perbandingan(label, nilai, keluar):
                dibuat.append("perbandingan.png (dari experiments/comparison.csv)")
            else:
                print("• perbandingan.png dilewati: butuh ≥2 percobaan")
    if gambar_sus(responden, keluar):
        dibuat.append("sus.png")
    else:
        print("• sus.png dilewati: eval/d4/sus.csv belum berisi jawaban q1..q10")

    if not dibuat:
        print("✘ tidak ada gambar yang bisa dibuat dari data yang ada")
        return 1
    print(f"\n✔ {len(dibuat)} gambar ditulis ke {keluar}")
    for d in dibuat:
        print(f"  - {d}")
    return 0


def _self_test() -> int:
    gagal = 0

    def cek(nama: str, syarat: bool, detail: str = "") -> None:
        nonlocal gagal
        if syarat:
            print(f"  ✔ {nama}")
        else:
            gagal += 1
            print(f"  ✘ {nama}{(' — ' + detail) if detail else ''}")

    # Skor SUS: seluruh jawaban netral (3) → 50. Kasus ekstrem memastikan arah skor benar.
    cek("SUS netral = 50", skor_sus([3] * 10) == 50.0, str(skor_sus([3] * 10)))
    cek("SUS sempurna = 100", skor_sus([5, 1] * 5) == 100.0)
    cek("SUS terburuk = 0", skor_sus([1, 5] * 5) == 0.0)
    try:
        skor_sus([3] * 9)
        cek("SUS menolak 9 jawaban", False)
    except ValueError:
        cek("SUS menolak 9 jawaban", True)
    try:
        skor_sus([6] * 10)
        cek("SUS menolak nilai di luar 1–5", False)
    except ValueError:
        cek("SUS menolak nilai di luar 1–5", True)

    cek("F1 sempurna", f1_dari(10, 10, 0, 0) == 1.0)
    cek("F1 tanpa positif = 0, bukan NaN", f1_dari(0, 0, 0, 0) == 0.0)
    cek("F1 separuh", abs(f1_dari(10, 5, 5, 5) - 0.5) < 1e-9)

    # Ringkasan per field: urut menaik & hanya percobaan yang diminta.
    contoh = [
        {"percobaan": "E0", "field": "total_amount", "n": "5", "tp": "5", "fp": "0", "fn": "0"},
        {"percobaan": "E0", "field": "po_date", "n": "5", "tp": "3", "fp": "0", "fn": "2"},
        {"percobaan": "E2", "field": "po_date", "n": "5", "tp": "5", "fp": "0", "fn": "0"},
    ]
    r = ringkas_per_field(contoh, "E0")
    cek(
        "ringkasan hanya memuat percobaan terpilih",
        [x[0] for x in r] == ["po_date", "total_amount"],
    )
    cek("ringkasan urut F1 menaik", r[0][1] < r[1][1], str(r))
    cek("daftar percobaan urut kemunculan", daftar_percobaan(contoh) == ["E0", "E2"])

    # comparison.csv: label dipakai apa adanya, baris tanpa angka dilewati (bukan 0,0).
    label, nilai = nilai_perbandingan_csv(
        [
            {"percobaan": "baseline provider=mock, prompt=v2", "mikro_f1": "0.9173"},
            {"percobaan": "rusak", "mikro_f1": ""},
            {"percobaan": "prompt v2", "mikro_f1": "0.9300"},
        ]
    )
    cek(
        "baris tanpa angka dilewati",
        label == ["baseline provider=mock, prompt=v2", "prompt v2"],
        str(label),
    )
    cek("nilai perbandingan terbaca", nilai == [0.9173, 0.93], str(nilai))
    cek(
        "label mikro per percobaan dari tabel",
        mikro_per_percobaan(contoh)[0] == ["E0", "E2"],
        str(mikro_per_percobaan(contoh)),
    )

    # Bentuk keluaran biner `eval` (tanpa kolom `percobaan`) harus terbaca.
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "metrics.csv"
        f.write_text(
            "field,n,tp,fp,fn,tn,precision,recall,f1,mean_confidence\n"
            "po_date,54,50,1,3,0,0.98,0.93,0.95,0.91\n",
            encoding="utf-8",
        )
        biner = baca_metrics(f, percobaan="E0-x")
        cek("metrics biner diberi label percobaan", biner and biner[0]["percobaan"] == "E0-x")
        cek("ringkasan biner tidak kosong", bool(ringkas_per_field(biner, "E0-x")))
        # Satu percobaan tidak boleh menghasilkan "perbandingan" (butuh ≥2 & matplotlib
        # tidak dipanggil sama sekali di jalur ini — penolakan terjadi sebelum import).
        cek("satu percobaan tidak digambar", not batang_perbandingan(["E0"], [0.9], Path(tmp)))

    print()
    if gagal == 0:
        print("✔ self-test lulus (grafik)")
        return 0
    print(f"✘ {gagal} pemeriksaan gagal")
    return 1


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Buat gambar BAB 5 dari CSV")
    ap.add_argument("--sumber", default="eval", help="folder berisi metrics.csv")
    ap.add_argument("--keluar", default="docs/bab5/gambar/bab5", help="folder keluaran PNG")
    ap.add_argument("--sus", default="eval/d4/sus.csv", help="berkas SUS per responden")
    ap.add_argument(
        "--percobaan",
        default=None,
        help=(
            "label percobaan untuk judul & grafik per field; "
            "default: manifest yang punya metrics.csv"
        ),
    )
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()

    def absolut(p: str) -> Path:
        path = Path(p)
        return path if path.is_absolute() else ROOT / path

    return bangun(
        absolut(args.sumber), absolut(args.keluar), absolut(args.sus), args.percobaan
    )


if __name__ == "__main__":
    sys.exit(main())
