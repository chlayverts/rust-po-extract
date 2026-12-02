#!/usr/bin/env python3
"""Alat bantu D4 — SUS, waktu manual vs sistem, dan grafik BAB 5.

**Mengapa Python, bukan Rust.** Angka D4 berasal dari manusia (kuesioner & stopwatch),
bukan dari aplikasi. Menaruhnya di biner `eval` akan membuat alat ukur ini ikut
memengaruhi build aplikasi, padahal yang dibutuhkan hanya: simpan jawaban, hitung skor,
buat grafik. Skrip ini membaca CSV yang diisi tangan dan menghasilkan Markdown + PNG yang
bisa langsung ditempel ke BAB 5.

Subperintah
-----------
    sus    1 file CSV 10 jawaban per responden → skor SUS + interpretasi
    waktu  2 file CSV observasi stopwatch      → rata-rata, penghematan, uji Wilcoxon
    grafik  file CSV/JSON hasil eksperimen     → PNG untuk BAB 5 (opsional matplotlib)
    contoh tulis CSV contoh (siap diedit) ke folder kerja

Format CSV (buat dengan `contoh`, lalu isi)
-------------------------------------------
`sus.csv`   : responden,q1,q2,...,q10        (skala 1–5; boleh ada kolom catatan)
`waktu.csv` : skenario,po,detik,field_dikoreksi
              skenario ∈ {manual, sistem}; satu baris per PO per skenario

Contoh pemakaian
----------------
    python3 tools/eval/d4_pengguna.py contoh --out eval/d4
    python3 tools/eval/d4_pengguna.py sus --input eval/d4/sus.csv
    python3 tools/eval/d4_pengguna.py waktu --input eval/d4/waktu.csv
    python3 tools/eval/d4_pengguna.py grafik --comparison eval/experiments/comparison.md

Semua keluaran ditulis ke `--out` (default `eval/d4`) sebagai berkas yang dapat dilampirkan
ke skripsi. Skrip tidak pernah mengarang data: bila CSV kosong, ia berhenti dengan pesan.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import re
import statistics
import sys
from pathlib import Path

# ---------------------------------------------------------------------------
# SUS
# ---------------------------------------------------------------------------

#: Kalimat instrumen SUS (Bahasa Indonesia). Disimpan di sini agar kuesioner yang dibagikan
#: ke responden dan yang dipakai menghitung skor tidak pernah berbeda versi — kesalahan
#: klasik pada skripsi yang menerjemahkan ulang saat menulis BAB 5.
SUS_ITEMS = [
    "Saya ingin sering menggunakan sistem ini.",
    "Saya merasa sistem ini terlalu rumit padahal seharusnya sederhana.",
    "Saya merasa sistem ini mudah digunakan.",
    "Saya rasa saya memerlukan bantuan teknis untuk dapat menggunakan sistem ini.",
    "Saya merasa bagian-bagian sistem ini berjalan selaras dengan baik.",
    "Saya merasa terlalu banyak ketidakkonsistenan pada sistem ini.",
    "Saya membayangkan kebanyakan orang akan cepat belajar menggunakan sistem ini.",
    "Saya merasa sistem ini sangat canggung untuk digunakan.",
    "Saya merasa sangat percaya diri saat menggunakan sistem ini.",
    "Saya perlu belajar banyak hal sebelum bisa mulai menggunakan sistem ini.",
]

#: Pola item genap (bernada negatif) — skor dibalik (6 − x) menurut Brooke (1996).
NEGATIF = {1, 3, 5, 7, 9}  # indeks 0-based untuk q2, q4, q6, q8, q10


def skor_sus(jawaban: list[int]) -> float:
    """Hitung skor SUS satu responden (0–100).

    Aturan asli Brooke: item ganjil memakai ``x - 1``, item genap ``5 - x``; jumlahnya
    dikali 2,5. Skor bukan persentase melainkan posisi pada skala 0–100 yang
    interpretasinya sudah dibakukan (lihat :func:`interpretasi_sus`).
    """
    if len(jawaban) != 10:
        raise ValueError(f"SUS memerlukan tepat 10 jawaban, diterima {len(jawaban)}")
    for i, x in enumerate(jawaban):
        if not 1 <= x <= 5:
            raise ValueError(
                f"jawaban q{i + 1} = {x} di luar skala 1–5. "
                "Skala 0/6 biasanya berarti responden salah membaca kuesioner; "
                "jangan dibulatkan diam-diam."
            )
    total = 0
    for i, x in enumerate(jawaban):
        total += (5 - x) if i in NEGATIF else (x - 1)
    return total * 2.5


def interpretasi_sus(skor: float) -> tuple[str, str]:
    """Kelas interpretasi berdasarkan adjective rating Bangor et al. (2009) + GRADE.

    Ambang ini yang dipakai luas di literatur; menuliskannya eksplisit mencegah
    klaim "skor 72 = sangat baik" yang tidak punya rujukan.
    """
    if skor >= 85:
        return "A / excellent", "Sangat baik — pengguna kemungkinan merekomendasikan sistem."
    if skor >= 72:
        return "B / good", "Baik — di atas rata-rata industri (rata-rata SUS ± 68)."
    if skor >= 52:
        return "C / OK", "Cukup — masih ada friksi nyata yang perlu diperbaiki."
    return "D–F / poor", "Kurang — perbaikan antarmuka/alur perlu didahulukan."


def baca_sus(path: Path) -> list[tuple[str, list[int]]]:
    if not path.exists():
        raise SystemExit(
            f"✘ {path} tidak ditemukan. Buat templatnya: "
            "python3 tools/eval/d4_pengguna.py contoh --out eval/d4"
        )
    with path.open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    if not rows:
        raise SystemExit(f"✘ {path} kosong — belum ada jawaban responden.")

    hasil = []
    for r in rows:
        nama = (r.get("responden") or "").strip() or f"R{len(hasil) + 1}"
        try:
            jawaban = [int(float(r[f"q{i}"])) for i in range(1, 11)]
        except (KeyError, TypeError, ValueError) as e:
            raise SystemExit(
                f"✘ kolom q1..q10 tidak lengkap/angka pada baris '{nama}': {e}"
            ) from e
        hasil.append((nama, jawaban))
    return hasil


def cmd_sus(args: argparse.Namespace) -> int:
    data = baca_sus(Path(args.input))
    skor = [(nama, skor_sus(j)) for nama, j in data]

    nilai = [s for _, s in skor]
    rata = statistics.mean(nilai)
    sd = statistics.stdev(nilai) if len(nilai) > 1 else 0.0
    # Galat baku → interval kepercayaan 95% (aproksimasi normal, cukup untuk n ≥ 5).
    galat = 1.96 * sd / math.sqrt(len(nilai)) if len(nilai) > 1 else 0.0
    kelas, catatan = interpretasi_sus(rata)

    baris = ["| Responden | Skor SUS |", "|---|---:|"]
    baris += [f"| {nama} | {s:.1f} |" for nama, s in skor]

    md = f"""# Hasil SUS (System Usability Scale)

Instrumen: 10 pertanyaan, skala 1–5, versi Bahasa Indonesia (lihat lampiran kuesioner).
Skor per responden dihitung dengan aturan Brooke (1996): item ganjil `x − 1`,
item genap `5 − x`, jumlah × 2,5.

{chr(10).join(baris)}

| Statistik | Nilai |
|---|---:|
| Responden | {len(nilai)} |
| Rata-rata | **{rata:.1f}** |
| Simpangan baku | {sd:.1f} |
| Interval kepercayaan 95% | {rata - galat:.1f} – {rata + galat:.1f} |
| Interpretasi | {kelas} |

{catatan}

## Yang harus ditulis apa adanya

- Jumlah responden {len(nilai)} orang. SUS lazim dilaporkan dengan 5–10 responden; sebutkan
  keterbatasan ini, jangan menyimpulkan "mewakili seluruh pengguna".
- Rata-rata industri SUS ± 68 (Sauro, 2011). Selisih terhadap 68 itulah yang bermakna,
  bukan angka mentahnya.
- Bila ada responden dengan jawaban seragam (semua 1 atau semua 5), periksa kembali
  pengisiannya — pola itu sering menandakan kuesioner tidak dibaca.
"""
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "sus.md").write_text(md, encoding="utf-8")
    print(md)
    print(f"✔ ditulis ke {out / 'sus.md'}")
    return 0


# ---------------------------------------------------------------------------
# Waktu manual vs sistem
# ---------------------------------------------------------------------------

def baca_waktu(path: Path) -> dict[str, list[tuple[str, float, int]]]:
    if not path.exists():
        raise SystemExit(
            f"✘ {path} tidak ditemukan. Buat templatnya: "
            "python3 tools/eval/d4_pengguna.py contoh --out eval/d4"
        )
    with path.open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    if not rows:
        raise SystemExit(f"✘ {path} kosong — belum ada observasi stopwatch.")

    data: dict[str, list[tuple[str, float, int]]] = {}
    for r in rows:
        skenario = (r.get("skenario") or "").strip().lower()
        if skenario not in ("manual", "sistem"):
            raise SystemExit(
                f"✘ skenario '{skenario}' tidak dikenal (harus `manual` atau `sistem`)"
            )
        try:
            detik = float(r["detik"])
            koreksi = int(float(r.get("field_dikoreksi") or 0))
        except (KeyError, TypeError, ValueError) as e:
            raise SystemExit(f"✘ kolom detik/field_dikoreksi tidak sah: {e}") from e
        if detik <= 0:
            raise SystemExit("✘ waktu harus > 0 detik; nol biasanya berarti lupa mencatat")
        data.setdefault(skenario, []).append((r.get("po", "?"), detik, koreksi))
    return data


def wilcoxon_approx(a: list[float], b: list[float]) -> tuple[float, float, str]:
    """Uji Wilcoxon signed-rank (aproksimasi normal) untuk sampel berpasangan.

    Dipakai karena data waktu hampir selalu miring (satu PO bisa jauh lebih lambat) dan
    jumlah pengamatan kecil. Aproksimasi normal dipakai agar tidak menambah dependensi;
    untuk n kecil hasilnya harus dibaca hati-hati dan disebut sebagai perkiraan.

    Semua selisih nol dibuang (aturan Wilcoxon). Bila tidak ada selisih, uji tidak bermakna.
    """
    if len(a) != len(b):
        raise ValueError("uji berpasangan memerlukan jumlah observasi yang sama")
    selisih = [x - y for x, y in zip(a, b) if x != y]
    n = len(selisih)
    if n == 0:
        return 1.0, 0.0, "tidak ada selisih — uji tidak dapat dijalankan"

    peringkat = sorted(range(n), key=lambda i: abs(selisih[i]))
    rank = [0.0] * n
    i = 0
    while i < n:
        j = i
        while j + 1 < n and abs(selisih[peringkat[j + 1]]) == abs(selisih[peringkat[i]]):
            j += 1
        rata_rank = (i + j) / 2 + 1
        for k in range(i, j + 1):
            rank[peringkat[k]] = rata_rank
        i = j + 1

    w_plus = sum(r for r, d in zip(rank, selisih) if d > 0)
    w_minus = sum(r for r, d in zip(rank, selisih) if d < 0)
    w = min(w_plus, w_minus)

    mu = n * (n + 1) / 4
    sigma = math.sqrt(n * (n + 1) * (2 * n + 1) / 24)
    z = (w - mu) / sigma if sigma else 0.0
    # p dua sisi dari fungsi galat (tanpa tabel z).
    p = math.erfc(abs(z) / math.sqrt(2))
    return p, z, f"W = {w:.1f} (n = {n})"


def cmd_waktu(args: argparse.Namespace) -> int:
    data = baca_waktu(Path(args.input))
    if "manual" not in data or "sistem" not in data:
        raise SystemExit(
            "✘ perlu dua skenario: `manual` dan `sistem`. "
            "Tanpa pembanding, tabel waktu tidak menjawab pertanyaan penelitian."
        )

    manual = data["manual"]
    sistem = data["sistem"]
    detik_manual = [d for _, d, _ in manual]
    detik_sistem = [d for _, d, _ in sistem]

    rata_manual = statistics.mean(detik_manual)
    rata_sistem = statistics.mean(detik_sistem)
    hemat = (rata_manual - rata_sistem) / rata_manual * 100 if rata_manual else 0.0
    koreksi_rata = statistics.mean([k for _, _, k in sistem])

    # Pasangan untuk uji: urutkan per nomor PO agar yang dibandingkan adalah dokumen sama.
    peta_manual = {po: d for po, d, _ in manual}
    pasangan = [(peta_manual[po], d) for po, d, _ in sistem if po in peta_manual]
    if len(pasangan) >= 5:
        p, z, info = wilcoxon_approx([a for a, _ in pasangan], [b for _, b in pasangan])
        uji = (
            f"p ≈ {p:.4f} (z = {z:.2f}, {info})"
            if p >= 0.0001
            else f"p < 0.0001 (z = {z:.2f}, {info})"
        )
        kesimpulan = (
            "perbedaan **signifikan** pada α = 0,05"
            if p < 0.05
            else "perbedaan **belum cukup bukti** untuk disebut signifikan pada α = 0,05"
        )
        catatan_uji = f"Uji Wilcoxon signed-rank (aproksimasi normal), {len(pasangan)} pasangan: {uji} → {kesimpulan}."
    else:
        catatan_uji = (
            f"Hanya {len(pasangan)} pasangan PO yang cocok antar-skenario; uji statistik "
            "tidak dijalankan (minimal 5). Laporkan rata-rata saja dan sebutkan keterbatasan ini."
        )

    md = f"""# Waktu Input: Manual vs Sistem

Observasi stopwatch per PO. Waktu sistem **termasuk** waktu koreksi di halaman review —
angka tanpa waktu koreksi akan menyesatkan karena menganggap hasil ekstraksi selalu benar.

| Skenario | n | Rata-rata (detik) | Median | Tercepat | Terlambat |
|---|---:|---:|---:|---:|---:|
| Manual | {len(detik_manual)} | {rata_manual:.1f} | {statistics.median(detik_manual):.1f} | {min(detik_manual):.1f} | {max(detik_manual):.1f} |
| Sistem | {len(detik_sistem)} | {rata_sistem:.1f} | {statistics.median(detik_sistem):.1f} | {min(detik_sistem):.1f} | {max(detik_sistem):.1f} |

- Penghematan waktu: **{hemat:.0f}%** ({rata_manual - rata_sistem:.1f} detik per PO).
- Rata-rata field dikoreksi operator per PO: **{koreksi_rata:.1f}** — indikator kualitas
  sekaligus bukti nilai *human-in-the-loop*.

{catatan_uji}

## Yang harus ditulis apa adanya

- Waktu manual bergantung pada kecepatan pengetik; sebutkan siapa respondennya.
- Sistem lebih cepat **bukan** berarti lebih benar. Pasangkan tabel ini dengan F1 dan
  presisi auto-accept dari `eval`.
- Bila waktu koreksi > 60 detik per PO, tuliskan sebagai temuan: berarti antarmuka review
  masih menjadi hambatan, bukan sekadar "sistem cepat".
"""
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "waktu.md").write_text(md, encoding="utf-8")
    print(md)
    print(f"✔ ditulis ke {out / 'waktu.md'}")
    return 0


# ---------------------------------------------------------------------------
# Grafik BAB 5
# ---------------------------------------------------------------------------

def parse_comparison(path: Path) -> tuple[list[str], list[dict[str, float]]]:
    """Baca tabel Markdown `comparison.md` hasil `eval compare`.

    Sengaja mem-parse laporan yang **sudah** dihasilkan biner Rust, bukan menghitung ulang
    dari CSV mentah: kalau alat grafik punya rumus sendiri, gambar di BAB 5 bisa berbeda
    dengan tabel di teks — persis jenis ketidakkonsistenan yang dicari penguji.
    """
    teks = path.read_text(encoding="utf-8")
    baris = [l for l in teks.splitlines() if l.strip().startswith("|")]
    if len(baris) < 3:
        raise SystemExit(f"✘ {path} tidak memuat tabel perbandingan.")

    header = [c.strip() for c in baris[0].strip("|").split("|")]
    rows = []
    for l in baris[2:]:
        sel = [c.strip() for c in l.strip("|").split("|")]
        if len(sel) != len(header):
            # Sel bergeser berarti tabel hasil Rust tidak konsisten; mengambil sebagian
            # baris akan menghasilkan grafik yang tampak benar dengan angka yang salah.
            raise SystemExit(
                f"✘ baris tabel tidak sejajar dengan header ({len(sel)} vs {len(header)} sel):\n"
                f"  {l.strip()}\n"
                "  Periksa laporan hasil `eval compare` sebelum membuat grafik."
            )
        row: dict[str, float] = {}
        for nama, nilai in zip(header, sel):
            m = re.match(r"^-?\d+(?:\.\d+)?", nilai.replace("%", "").replace(",", "."))
            if m:
                row[nama] = float(m.group(0))
        if row:
            rows.append(row)
    if not rows:
        raise SystemExit(f"✘ {path} tidak memuat baris data yang bisa dibaca.")
    return header, rows


def pendek(teks: str, batas: int) -> str:
    """Pendekkan label untuk sumbu grafik tanpa memotong di tengah kata."""
    if len(teks) <= batas:
        return teks
    potong = teks[:batas].rsplit(" ", 1)[0]
    return (potong or teks[:batas]) + "…"


def cmd_grafik(args: argparse.Namespace) -> int:
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    sumber = args.comparison
    if sumber is None:
        kandidat = Path("eval/experiments/comparison.md")
        if not kandidat.exists():
            raise SystemExit(
                "✘ tidak ada eval/experiments/comparison.md. Jalankan `make eval-prompt` "
                "(atau `eval compare ...`) lebih dulu, atau tunjuk berkas dengan --comparison."
            )
        sumber = str(kandidat)

    jalur = Path(sumber)
    if not jalur.exists():
        raise SystemExit(f"✘ {jalur} tidak ditemukan. Jalankan `make eval-prompt` lebih dulu.")
    header, rows = parse_comparison(jalur)
    label_key = header[0]
    f1_key = next((h for h in header if "F1" in h), None)
    if f1_key is None:
        raise SystemExit("✘ kolom F1 tidak ditemukan pada tabel perbandingan.")

    # Label asli lebih informatif daripada angka: ambil dari kolom pertama tabel apa adanya.
    baris_teks = [
        l for l in jalur.read_text(encoding="utf-8").splitlines() if l.strip().startswith("|")
    ][2:]
    label_asli = [l.strip("|").split("|")[0].strip() for l in baris_teks][: len(rows)]
    # Untuk sumbu grafik, label panjang dipendekkan; CSV tetap memakai label utuh agar
    # tabel di BAB 5 tidak kehilangan informasi yang dibutuhkan pembaca.
    label_sumbu = [pendek(l, 26) for l in label_asli]
    nilai = [r[f1_key] for r in rows]

    # CSV selalu ditulis (dipakai sebagai data grafik di Excel/Sheets bila matplotlib absen).
    csv_path = out / "grafik-f1.csv"
    with csv_path.open("w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["percobaan", "f1_mikro"])
        for lb, v in zip(label_asli, nilai):
            w.writerow([lb, v])

    png = out / "grafik-f1.png"
    try:
        import matplotlib  # noqa: F401

        matplotlib.use("Agg")
        import matplotlib.pyplot as plt

        gambar, ax = plt.subplots(figsize=(max(6, 1.2 * len(nilai)), 3.6))
        ax.bar(range(len(nilai)), nilai, color="#2f6f9f")
        ax.set_ylim(0, 1)
        ax.set_ylabel("F1 mikro")
        ax.set_xticks(range(len(nilai)))
        ax.set_xticklabels(label_sumbu, rotation=20, ha="right", fontsize=8)
        ax.set_title("F1 mikro per konfigurasi")
        for i, v in enumerate(nilai):
            ax.text(i, v + 0.02, f"{v:.3f}", ha="center", fontsize=8)
        gambar.tight_layout()
        gambar.savefig(png, dpi=200)
        plt.close(gambar)
        print(f"✔ grafik PNG: {png}")
    except ImportError:
        print(
            "• matplotlib tidak terpasang — PNG dilewati, CSV tetap ditulis.\n"
            "  Pasang: python3 -m pip install matplotlib\n"
            "  Untuk skripsi, grafik dari CSV di Excel/Sheets juga sah dan lebih mudah diubah."
        )

    print(f"✔ data grafik: {csv_path}")
    print(f"  {len(nilai)} konfigurasi, F1 {min(nilai):.3f}–{max(nilai):.3f}")
    print(f"  kolom terpakai: {f1_key}")

    # Skrip singkat untuk menempel tabel di BAB 5 (Markdown siap salin).
    tabel = out / "grafik-f1.md"
    isi = [f"| Percobaan | {f1_key} |", "|---|---:|"]
    isi += [f"| {lb} | {v:.3f} |" for lb, v in zip(label_asli, nilai)]
    tabel.write_text("\n".join(isi) + "\n", encoding="utf-8")
    print(f"✔ tabel siap tempel: {tabel}")
    return 0


# ---------------------------------------------------------------------------
# Contoh CSV
# ---------------------------------------------------------------------------

def cmd_contoh(args: argparse.Namespace) -> int:
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    sus = out / "sus.csv"
    if not sus.exists():
        with sus.open("w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(["responden"] + [f"q{i}" for i in range(1, 11)])
            w.writerow(["R1"] + [""] * 10)
        print(f"✔ templat SUS: {sus}")

    waktu = out / "waktu.csv"
    if not waktu.exists():
        with waktu.open("w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(["skenario", "po", "detik", "field_dikoreksi"])
            for po in ("PO-0001", "PO-0002", "PO-0003"):
                w.writerow(["manual", po, "", ""])
            for po in ("PO-0001", "PO-0002", "PO-0003"):
                w.writerow(["sistem", po, "", ""])
        print(f"✔ templat waktu: {waktu}")

    kuesioner = out / "kuesioner-sus.md"
    isi = ["# Kuesioner SUS (System Usability Scale)", ""]
    isi.append("Petunjuk untuk responden: beri nilai 1–5 untuk setiap pernyataan.")
    isi.append("1 = sangat tidak setuju, 5 = sangat setuju. Tidak ada jawaban benar/salah.")
    isi.append("")
    isi.append("| No | Pernyataan | 1 | 2 | 3 | 4 | 5 |")
    isi.append("|---|---|---|---|---|---|---|")
    for i, item in enumerate(SUS_ITEMS, 1):
        isi.append(f"| {i} | {item} | ☐ | ☐ | ☐ | ☐ | ☐ |")
    isi.append("")
    isi.append("Catatan: pernyataan 2, 4, 6, 8, 10 bernada negatif dan skornya dibalik saat dihitung.")
    kuesioner.write_text("\n".join(isi) + "\n", encoding="utf-8")
    print(f"✔ kuesioner siap cetak: {kuesioner}")

    print(
        "\nIsi CSV tersebut, lalu jalankan:\n"
        f"  python3 tools/eval/d4_pengguna.py sus --input {sus}\n"
        f"  python3 tools/eval/d4_pengguna.py waktu --input {waktu}"
    )
    return 0


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------

def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(
        description="D4: SUS, waktu manual vs sistem, dan grafik BAB 5",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="Contoh: python3 tools/eval/d4_pengguna.py contoh --out eval/d4",
    )
    # `--out` boleh ditulis sebelum maupun sesudah subperintah (sama seperti biner `eval`):
    # menaruhnya hanya di induk membuat contoh di dokumentasi gagal dengan pesan argparse
    # yang membingungkan.
    p.add_argument("--out", dest="out", default="eval/d4", help="folder keluaran (default: eval/d4)")
    sub = p.add_subparsers(dest="cmd", required=True)

    s1 = sub.add_parser("sus", help="hitung skor SUS dari CSV jawaban")
    s1.add_argument("--input", default="eval/d4/sus.csv")
    s1.add_argument("--out", dest="out", default=argparse.SUPPRESS, help=argparse.SUPPRESS)
    s1.set_defaults(func=cmd_sus)

    s2 = sub.add_parser("waktu", help="bandingkan waktu manual vs sistem")
    s2.add_argument("--input", default="eval/d4/waktu.csv")
    s2.add_argument("--out", dest="out", default=argparse.SUPPRESS, help=argparse.SUPPRESS)
    s2.set_defaults(func=cmd_waktu)

    s3 = sub.add_parser("grafik", help="buat grafik F1 dari comparison.md")
    s3.add_argument("--comparison", default=None, help="path comparison.md hasil eval compare")
    s3.add_argument("--out", dest="out", default=argparse.SUPPRESS, help=argparse.SUPPRESS)
    s3.set_defaults(func=cmd_grafik)

    s4 = sub.add_parser("contoh", help="tulis templat CSV & kuesioner")
    s4.add_argument("--out", dest="out", default=argparse.SUPPRESS, help=argparse.SUPPRESS)
    s4.set_defaults(func=cmd_contoh)

    args = p.parse_args(argv)
    return args.func(args)


# ---------------------------------------------------------------------------
# Uji mandiri (`python3 tools/eval/d4_pengguna.py --self-test`)
# ---------------------------------------------------------------------------
# Dijalankan tanpa pytest karena repo ini hanya memerlukan Python 3.10+; menambah dependensi
# uji untuk tiga fungsi hitung akan membuat `make verify-all` gagal di mesin yang bersih.

def _self_test() -> int:
    galat: list[str] = []

    def cek(syarat: bool, pesan: str) -> None:
        if not syarat:
            galat.append(pesan)

    # SUS: semua jawaban netral (3) → skor 50, karena tiap item menyumbang 2 dari 4.
    cek(skor_sus([3] * 10) == 50.0, f"SUS netral harus 50, dapat {skor_sus([3] * 10)}")
    # Semua sangat setuju (5): item positif penuh, item negatif nol → (5*4 + 5*0)*2,5 = 50.
    cek(skor_sus([5] * 10) == 50.0, "SUS semua 5 harus 50 (item negatif membalik)")
    # Pola "sempurna": positif 5, negatif 1 → (5*4 + 5*4)*2,5 = 100.
    sempurna = [5 if i % 2 == 0 else 1 for i in range(10)]
    cek(skor_sus(sempurna) == 100.0, f"SUS sempurna harus 100, dapat {skor_sus(sempurna)}")
    try:
        skor_sus([7] * 10)
        galat.append("skala di luar 1–5 harus ditolak")
    except ValueError:
        pass
    try:
        skor_sus([3] * 9)
        galat.append("jumlah jawaban selain 10 harus ditolak")
    except ValueError:
        pass

    # Interpretasi harus monoton: skor lebih tinggi tidak boleh turun kelas.
    urutan = [interpretasi_sus(s)[0] for s in (10, 60, 75, 90)]
    cek(len(set(urutan)) == 4, f"kelas interpretasi harus berbeda: {urutan}")

    # Wilcoxon: selisih konsisten positif → p kecil; selisih nol semua → tidak bermakna.
    a = [500, 520, 480, 610, 550]
    b = [90, 85, 100, 70, 88]
    p, _, _ = wilcoxon_approx(a, b)
    cek(p < 0.10, f"selisih besar harus menghasilkan p kecil, dapat {p}")
    p0, _, info = wilcoxon_approx([10, 10], [10, 10])
    cek(p0 == 1.0 and "tidak ada selisih" in info, "selisih nol harus dilaporkan apa adanya")

    # Parsing tabel comparison.md: angka persen tidak boleh dianggap F1.
    contoh = Path("/tmp/_d4_self_test_comparison.md")
    contoh.write_text(
        "| Percobaan | Dokumen | F1 mikro | Presisi auto-accept |\n"
        "|---|---:|---:|---:|\n"
        "| A | 24 | 0.912 | 100.0% |\n"
        "| B | 24 | 0.951 | 95.6% |\n",
        encoding="utf-8",
    )
    header, rows = parse_comparison(contoh)
    contoh.unlink(missing_ok=True)
    cek(len(rows) == 2, f"harus ada 2 baris, dapat {len(rows)}")
    cek(rows[0].get("F1 mikro") == 0.912, "F1 baris pertama harus 0.912")
    cek("Presisi auto-accept" in header, "kolom presisi harus terdeteksi")
    cek(pendek("prompt=v2, model=gpt-4o-mini, teks=tesseract", 20).endswith("…"), "label panjang dipendekkan")

    # Baris yang selnya tidak sejajar harus menggagalkan parsing, bukan dilewati diam-diam:
    # grafik dari baris sebagian akan tampak benar tetapi angkanya salah kolom.
    rusak = Path("/tmp/_d4_self_test_rusak.md")
    rusak.write_text(
        "| Percobaan | F1 mikro |\n|---|---:|\n| A | 0.912 | 100.0% |\n", encoding="utf-8"
    )
    try:
        parse_comparison(rusak)
        galat.append("baris tak sejajar harus ditolak")
    except SystemExit as e:
        cek("tidak sejajar" in str(e), f"pesan harus menjelaskan penyebab: {e}")
    finally:
        rusak.unlink(missing_ok=True)

    if galat:
        print("✘ self-test gagal:")
        for g in galat:
            print("  -", g)
        return 1
    print("✔ self-test lulus (SUS, Wilcoxon, parser tabel)")
    return 0


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        sys.exit(_self_test())
    sys.exit(main())
