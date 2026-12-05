#!/usr/bin/env python3
"""Susun bahan BAB 4–5 dari **keluaran nyata** biner `eval`.

## Masalah yang diselesaikan

Angka di skripsi harus bisa dilacak sampai berkas hasilnya. Tetapi keluaran `eval`
tersebar: `report.md`, `metrics.csv`, `details.csv` di folder `--out`, lalu
`experiments/<kode>-<waktu>/manifest.json` per percobaan. Menyalin manual ke dokumen
mengundang salah angka dan kehilangan jejak asal.

Skrip ini membaca keluaran itu (tanpa menjalankan apa pun) dan menghasilkan:

    docs/bab5/bab5-bahan.md      tabel siap tempel + narasi + daftar gambar
    docs/bab5/metrics.csv        gabungan seluruh percobaan (satu baris per field)
    docs/bab5/lampiran-gambar.md daftar gambar yang harus diambil + nama berkasnya

## Aturan yang dijaga

1. **Tidak pernah mengarang angka.** Semua angka berasal dari `metrics.csv`/`manifest.json`.
   Bila sebuah percobaan belum ada, tabelnya diberi status "belum dijalankan" — bukan
   diisi tebakan.
2. **Satu sumber per tabel.** Setiap tabel mencantumkan berkas asalnya, sehingga penguji
   dapat membukanya sendiri.
3. **Peringatan manifest dibawa apa adanya.** Provider `mock`, Tesseract tidak tersedia,
   dan sejenisnya adalah batasan yang wajib tampil di samping angka, bukan disembunyikan.

Pemakaian:
    python3 tools/bab5/susun.py                      # baca eval/ dan evalrc default
    python3 tools/bab5/susun.py --out eval-ci --dst docs/bab5
    python3 tools/bab5/susun.py --self-test          # uji parser tanpa berkas nyata
"""

from __future__ import annotations

import argparse
import csv
import json
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Urutan tampil field di tabel: yang paling penting bagi penelitian lebih dulu.
FIELD_ORDER = [
    "po_number",
    "po_date",
    "supplier.name",
    "supplier.npwp",
    "subtotal",
    "tax_amount",
    "total_amount",
    "items.count",
    "items[].description",
    "items[].qty",
    "items[].unit",
    "items[].unit_price",
    "items[].line_total",
]

# Nama kolom kanonik di metrics.csv (dibaca dari render_csv di eval/src/main.rs).
METRIC_COLUMNS = [
    "field",
    "n",
    "tp",
    "fp",
    "fn",
    "tn",
    "precision",
    "recall",
    "f1",
    "mean_confidence",
]


@dataclass
class Baris:
    """Satu baris metrik per field."""

    field: str
    n: int
    tp: int
    fp: int
    fn: int
    tn: int
    precision: float
    recall: float
    f1: float
    mean_confidence: float | None


@dataclass
class Percobaan:
    """Satu percobaan: manifest + metrik per field + ringkasan."""

    kode: str
    label: str
    folder: Path
    manifest: dict
    metrik: list[Baris] = field(default_factory=list)
    # Ringkasan faktual untuk percobaan yang tidak punya tabel F1 per field
    # (E5, E6, E6b). Dibaca dari penanda di laporan, lihat `baca_penanda`.
    catatan: str = ""

    @property
    def config(self) -> dict:
        return self.manifest.get("config", {})

    @property
    def environment(self) -> dict:
        return self.manifest.get("environment", {})

    @property
    def warnings(self) -> list[str]:
        return self.manifest.get("warnings", []) or []

    @property
    def result(self) -> dict:
        return self.manifest.get("result", {})

    def micro_f1(self) -> float:
        """Mikro F1: dihitung ulang dari baris field bila ada, dibaca dari manifest bila tidak.

        Alasan menghitung ulang: bila ringkasan dan tabel tidak sepakat, yang benar adalah
        tabel. Rumusnya rerata tertimbang support (bukan rerata biasa) karena field item
        punya ratusan contoh sedangkan field dokumen hanya puluhan.

        **Cadangan yang penting**: biner `eval` menulis `metrics.csv` di `eval/` (bukan di
        dalam folder percobaan), sehingga `self.metrik` sering kosong. Dulu fungsi ini
        langsung mengembalikan 0,0 dan rekap percobaan menampilkan **Mikro F1 0.000**
        padahal manifest menyimpan 0,917 — angka yang salah, bukan angka yang hilang.
        """
        tp = sum(b.tp for b in self.metrik)
        fp = sum(b.fp for b in self.metrik)
        fn = sum(b.fn for b in self.metrik)
        if tp + fp + fn == 0:
            nilai = self.result.get("f1_micro")
            try:
                return float(nilai) if nilai is not None else 0.0
            except (TypeError, ValueError):
                return 0.0
        return 2 * tp / (2 * tp + fp + fn)



# ---------------------------------------------------------------------------
# Pembacaan berkas
# ---------------------------------------------------------------------------


def baca_metrics(path: Path) -> list[Baris]:
    """Baca metrics.csv. Kolom hilang atau nilai kosong tidak membuat skrip gagal —
    sebuah baris yang tidak terbaca dilewati dan dilaporkan.

    Dua bentuk diterima, karena keduanya nyata di repo:

    1. **Keluaran biner `eval`** (`eval/metrics.csv`): hanya metrik per field, tanpa
       kolom percobaan — konteksnya ada di manifest percobaan.
    2. **Gabungan** (`docs/bab5/metrics.csv`): kolom `percobaan`/`dokumen` ditambahkan.

    Dulu fungsi ini hanya menerima bentuk (2), sehingga angka resmi pertama yang masuk
    repo justru membuat `make bab5` berhenti dengan "kehilangan kolom: percobaan".
    """
    if not path.exists():
        return []

    baris: list[Baris] = []
    with path.open(encoding="utf-8", newline="") as fh:
        for row in csv.DictReader(fh):
            try:
                baris.append(
                    Baris(
                        field=(row.get("field") or "").strip(),
                        n=int(row.get("n") or 0),
                        tp=int(row.get("tp") or 0),
                        fp=int(row.get("fp") or 0),
                        fn=int(row.get("fn") or 0),
                        tn=int(row.get("tn") or 0),
                        precision=float(row.get("precision") or 0.0),
                        recall=float(row.get("recall") or 0.0),
                        f1=float(row.get("f1") or 0.0),
                        mean_confidence=(
                            float(row["mean_confidence"])
                            if (row.get("mean_confidence") or "").strip()
                            else None
                        ),
                    )
                )
            except (TypeError, ValueError):
                continue
    return urutkan_baris(baris)


def urutkan_baris(baris: list[Baris]) -> list[Baris]:
    def kunci(b: Baris) -> tuple[int, str]:
        try:
            return (FIELD_ORDER.index(b.field), "")
        except ValueError:
            return (len(FIELD_ORDER), b.field)

    return sorted(baris, key=kunci)


PENANDA = "bab5-ringkas:"


def baca_penanda(folder: Path) -> str:
    """Ambil satu baris ringkasan dari `report.md` percobaan, bila ada.

    Sebagian percobaan tidak menghasilkan tabel F1 per field: E5 (validasi),
    E6 (sapuan ambang), E6b (ketahanan berkas). Tanpa ringkasan, barisnya di
    rekap hanya berisi "—" dan pembaca tidak tahu apa yang diukur — atau lebih
    buruk, angka 0.000 terbaca sebagai kegagalan model.

    Sumbernya tetap laporan percobaan itu sendiri (`eval/src` menulis baris
    bertanda `bab5-ringkas:`), bukan angka yang diketik di skrip ini.
    """
    laporan = folder / "report.md"
    if not laporan.exists():
        return ""
    for line in laporan.read_text(encoding="utf-8").splitlines():
        teks = line.strip()
        if PENANDA in teks:
            return teks.split(PENANDA, 1)[1].strip().replace("|", "/")
    return ""


# Folder percobaan yang letaknya bukan di bawah `out/experiments` (suite tambahan).
# E6b ditulis ke `out/fixture/experiments` supaya tidak menimpa E6 yang memakai jalur
# teks sintetis; keduanya harus muncul berdampingan di rekap BAB 5.
SUITE_TAMBAHAN = ("fixture",)


def _percobaan_di(exp_root: Path) -> list[Percobaan]:
    """Baca `manifest.json` di bawah satu folder `experiments/`."""
    if not exp_root.is_dir():
        return []
    hasil: list[Percobaan] = []
    for folder in sorted(exp_root.iterdir()):
        man_path = folder / "manifest.json"
        if not folder.is_dir() or not man_path.exists():
            continue
        try:
            manifest = json.loads(man_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            continue
        metrik = baca_metrics(folder / "metrics.csv")
        hasil.append(
            Percobaan(
                kode=str(manifest.get("code", "?")),
                label=str(manifest.get("label", folder.name)),
                folder=folder,
                manifest=manifest,
                metrik=metrik,
                catatan=baca_penanda(folder),
            )
        )
    return hasil


def baca_percobaan(base: Path) -> list[Percobaan]:
    """Baca seluruh `experiments/*/manifest.json` di bawah `base`, terurut waktu.

    Ikut membaca suite tambahan (`fixture/experiments`). Tanpa itu, E6b yang sengaja
    ditulis terpisah tidak pernah sampai ke dokumen — percobaannya berjalan, angkanya
    tersimpan, tetapi tidak muncul di tabel rekap.
    """
    hasil = _percobaan_di(base / "experiments")
    for nama in SUITE_TAMBAHAN:
        hasil.extend(_percobaan_di(base / nama / "experiments"))

    # Urutkan: kode E0, E1, ... lalu waktu mulai. `E6b` setelah `E6` karena akhiran
    # huruf dibandingkan sebagai teks.
    def kunci(p: Percobaan) -> tuple[int, str, str]:
        m = re.match(r"E(\d+)", p.kode)
        return (int(m.group(1)) if m else 99, p.kode, str(p.manifest.get("started_at", "")))

    return sorted(hasil, key=kunci)


def baca_laporan_pratinjau(path: Path) -> list[Baris]:
    """Baca `eval/report_preview.md` (mirror Python) sebagai **bahan latihan**, bukan hasil.

    Tabelnya berbentuk markdown: `| \`field\` | N | TP | FP | FN | TN | P | R | F1 |`.
    Nilai keyakinan tidak ada di pratinjau (heuristik tidak menghasilkan skor), jadi
    kolom itu dikosongkan — bukan diisi nol, agar tidak terbaca "keyakinan 0".
    """
    if not path.exists():
        return []

    baris: list[Baris] = []
    pola = re.compile(r"^\|\s*`([^`]+)`\s*\|(.*)\|\s*$")
    for line in path.read_text(encoding="utf-8").splitlines():
        m = pola.match(line.strip())
        if not m:
            continue
        kolom = [c.strip() for c in m.group(2).split("|")]
        if len(kolom) < 8:
            continue
        try:
            baris.append(
                Baris(
                    field=m.group(1).strip(),
                    n=int(kolom[0]),
                    tp=int(kolom[1]),
                    fp=int(kolom[2]),
                    fn=int(kolom[3]),
                    tn=int(kolom[4]),
                    precision=float(kolom[5]),
                    recall=float(kolom[6]),
                    f1=float(kolom[7]),
                    mean_confidence=None,
                )
            )
        except ValueError:
            continue
    return urutkan_baris(baris)


def ringkas_pratinjau(path: Path) -> tuple[float, int] | None:
    """Ambil (mikro F1, jumlah dokumen) dari `eval/report_preview.md`.

    Angka pembanding **tidak boleh diketik tangan** di dalam kalimat: pratinjau
    dibangkitkan ulang oleh `tools/eval/preview.py` setiap kali dijalankan, dan
    kalimat yang menyebut angka lama akan diam-diam jadi bohong. Bila angka tidak
    ditemukan, kembalikan `None` dan pemanggil memakai kalimat tanpa angka.
    """
    if not path.exists():
        return None
    teks = path.read_text(encoding="utf-8")

    mikro = None
    m = re.search(r"Mikro F1\s*=\s*([0-9.]+)", teks)
    if m:
        try:
            mikro = float(m.group(1))
        except ValueError:
            mikro = None

    dok = None
    m = re.search(r"Dokumen dievaluasi:\s*\*\*(\d+)\*\*", teks)
    if m:
        dok = int(m.group(1))
    if mikro is None or dok is None:
        return None
    return mikro, dok


def baca_hasil_utama(base: Path) -> tuple[list[Baris], dict | None]:
    """Baca `metrics.csv` + `manifest.json` terakhir (keluaran `eval run`)."""
    metrik = baca_metrics(base / "metrics.csv")
    manifest: dict | None = None

    # `eval run` menulis manifest ke experiments/E0-*/manifest.json; ambil yang terbaru.
    kandidat = baca_percobaan(base)
    e0 = [p for p in kandidat if p.kode.startswith("E0")]
    if e0:
        manifest = e0[-1].manifest
    return metrik, manifest


# ---------------------------------------------------------------------------
# Penyajian
# ---------------------------------------------------------------------------


def fmt(x: float | None, digit: int = 3) -> str:
    return "—" if x is None else f"{x:.{digit}f}"


def relatif(path: Path) -> str:
    """Path relatif ke akar repo bila memungkinkan — dokumen harus portabel.

    Path absolut membuat dokumen tidak bisa dipakai orang lain (dan membocorkan susunan
    folder mesin pembuatnya).
    """
    try:
        return str(path.resolve().relative_to(ROOT))
    except (ValueError, OSError):
        return str(path)


def tabel_metrik(metrik: list[Baris], judul: str, sumber: str) -> str:
    if not metrik:
        return (
            f"## {judul}\n\n"
            f"> **Belum ada data.** Jalankan percobaan yang menghasilkan `{sumber}`, "
            "lalu susun ulang bahan ini (`make bab5`).\n"
        )

    out = [f"## {judul}\n", f"Sumber: `{sumber}`\n"]
    out.append("| Field | N | TP | FP | FN | Precision | Recall | F1 | Keyakinan |")
    out.append("|---|---|---|---|---|---|---|---|---|")
    for b in metrik:
        out.append(
            f"| `{b.field}` | {b.n} | {b.tp} | {b.fp} | {b.fn} | "
            f"{fmt(b.precision)} | {fmt(b.recall)} | {fmt(b.f1)} | {fmt(b.mean_confidence)} |"
        )

    tp = sum(b.tp for b in metrik)
    fp = sum(b.fp for b in metrik)
    fn = sum(b.fn for b in metrik)
    mikro = 2 * tp / (2 * tp + fp + fn) if (tp + fp + fn) else 0.0
    out.append("")
    out.append(f"**Mikro F1 = {mikro:.3f}** (TP {tp}, FP {fp}, FN {fn})\n")
    return "\n".join(out) + "\n"


def tabel_percobaan(percobaan: list[Percobaan]) -> str:
    """Tabel rekap seluruh percobaan — inti BAB 5."""
    if not percobaan:
        return (
            "## Rekap percobaan\n\n"
            "> Belum ada `experiments/*/manifest.json`. Bagian ini terisi otomatis setelah\n"
            "> percobaan dijalankan (lihat perintah di `docs/10`).\n"
        )

    out = [
        "## Rekap percobaan\n",
        "| Kode | Konfigurasi | Dokumen | Mikro F1 | Dokumen tepat | Auto-accept benar | Peringatan |",
        "|---|---|---|---|---|---|---|",
    ]
    for p in percobaan:
        cfg = p.config
        konfig = (
            f"provider `{cfg.get('provider', '?')}`, prompt `{cfg.get('prompt', '?')}`, "
            f"OCR `{cfg.get('ocr', '?')}`, model `{cfg.get('model', '?')}`"
        )
        res = p.result
        dok = res.get("documents", p.manifest.get("documents", 0))
        tepat = res.get("exact_rate")
        if tepat is None and isinstance(dok, int) and dok:
            n_exact = res.get("documents_exact")
            tepat = (n_exact / dok) if isinstance(n_exact, int) else None
        tepat_txt = f"{tepat * 100:.1f}%" if isinstance(tepat, (int, float)) else "—"

        aa_total = res.get("auto_accept_total")
        aa_wrong = res.get("auto_accept_wrong")
        if isinstance(aa_total, int) and isinstance(aa_wrong, int):
            aa_txt = f"{aa_total - aa_wrong}/{aa_total} benar"
            if aa_wrong:
                aa_txt += " ⚠"
        else:
            aa_txt = "—"

        warn = "; ".join(p.warnings[:2]) if p.warnings else "—"
        if len(p.warnings) > 2:
            warn += f" (+{len(p.warnings) - 2})"

        # Percobaan tanpa tabel F1 (E5/E6/E6b) tidak boleh tampil "0.000": itu
        # terbaca sebagai model gagal total, padahal metriknya memang bukan F1.
        if p.catatan and not p.metrik:
            # Ringkasannya sudah menyebut apa yang diukur; konfigurasi mentah
            # ("provider ?, model ?") hanya menambah kolom tanpa informasi.
            # Begitu juga "0.0%" dan "0/0 benar": manifest kalibrasi tidak mengukur
            # kedua hal itu, dan nol terbaca sebagai kegagalan.
            mikro_txt, tepat_txt, aa_txt = "—", "—", "—"
            konfig = p.catatan
        else:
            mikro_txt = f"{p.micro_f1():.3f}"
        out.append(
            f"| `{p.kode}` | {konfig} | {dok} | {mikro_txt} | {tepat_txt} | {aa_txt} | {warn} |"
        )

    out.append("")
    out.append("Setiap baris dapat dibuka ulang:")
    for p in percobaan:
        out.append(f"- `{p.kode}` → `{p.folder.relative_to(ROOT) if p.folder.is_relative_to(ROOT) else p.folder}/`")
    return "\n".join(out) + "\n"


def bagian_lingkungan(percobaan: list[Percobaan]) -> str:
    """Batasan lingkungan yang WAJIB ikut di BAB 4/5, bukan disimpan di catatan pribadi."""
    if not percobaan:
        return ""

    # Percobaan yang benar-benar mengukur F1 (biasanya baseline). Manifest kalibrasi
    # hanya merekam konfigurasi — peringatannya ("angka ada di report.md") adalah
    # catatan internal harness, bukan keterbatasan penelitian, dan tidak boleh masuk
    # daftar keterbatasan BAB 5.
    bermetrik = [q for q in percobaan if not q.catatan]
    p = (bermetrik or percobaan)[-1]
    env = p.environment
    baris = [
        "## Kondisi lingkungan saat percobaan\n",
        "| Aspek | Nilai | Arti bagi pembaca |",
        "|---|---|---|",
        f"| OS | `{env.get('os', '?')}` | lingkungan uji, bukan lingkungan produksi |",
    ]

    tess = env.get("tesseract_available")
    baris.append(
        "| Tesseract | {} | {} |".format(
            "tersedia" if tess else "**tidak tersedia**",
            "OCR sungguhan dipakai"
            if tess
            else "hasil E1 tidak dapat diukur di mesin ini; butuh Tesseract",
        )
    )
    pop = env.get("poppler_available")
    baris.append(
        "| Poppler | {} | {} |".format(
            "tersedia" if pop else "**tidak tersedia**",
            "PDF text layer & rasterisasi tersedia"
            if pop
            else "PDF hanya lewat text layer bila ada",
        )
    )
    baris.append(
        f"| Versi aplikasi | `{env.get('app_version', '?')}` | — |"
    )
    baris.append(f"| Versi prompt | `{env.get('prompt_version', '?')}` | template yang benar-benar dimuat |")

    # Peringatan percobaan bermetrik saja. Manifest kalibrasi mencatat "angkanya ada
    # di report.md" — itu catatan internal harness, bukan batas penelitian, dan tidak
    # layak dikutip sebagai keterbatasan di BAB 5.
    peringatan: list[str] = []
    for q in bermetrik or percobaan:
        for w in q.warnings:
            if w not in peringatan:
                peringatan.append(w)
    if peringatan:
        baris.append("")
        baris.append("**Peringatan yang tercatat pada manifest** (harus disebut di BAB 5):")
        for w in peringatan:
            baris.append(f"- {w}")
    return "\n".join(baris) + "\n"


def bagian_metode(metrik: list[Baris], manifest: dict | None) -> str:
    """Cara menghitung: definisi TP/FP/FN per jenis field, supaya dapat direplikasi."""
    item_n = sum(b.n for b in metrik if b.field.startswith("items[]"))
    dok_n = sum(b.n for b in metrik if not b.field.startswith("items[]"))
    tol = "—"
    if manifest:
        cfg = manifest.get("config", {})
        if "tolerance" in cfg:
            tol = f"Rp {cfg['tolerance']}"

    return (
        "## Definisi metrik yang dipakai\n"
        "\n"
        "| Istilah | Arti di penelitian ini |\n"
        "|---|---|\n"
        "| TP | nilai sistem sama dengan ground truth (nominal: selisih ≤ toleransi) |\n"
        "| FP | sistem mengisi nilai, ground truth kosong **atau** nilainya berbeda |\n"
        "| FN | ground truth berisi, sistem mengosongkan |\n"
        "| TN | keduanya kosong (field opsional yang memang tidak ada di dokumen) |\n"
        "| Precision | TP / (TP + FP) |\n"
        "| Recall | TP / (TP + FN) |\n"
        "| F1 | rata-rata harmonik precision & recall |\n"
        "| Mikro F1 | dihitung dari total TP/FP/FN seluruh field — field dengan banyak contoh (item) berbobot lebih besar |\n"
        "\n"
        f"Jumlah contoh pada laporan ini: **{dok_n}** untuk field tingkat dokumen dan "
        f"**{item_n}** untuk field tingkat item. Toleransi nominal: {tol}.\n"
        "\n"
        "> **Mengapa mikro, bukan makro saja.** Field item punya ratusan contoh sedangkan\n"
        "> field dokumen hanya puluhan. Rerata biasa (makro) akan memberi bobot sama pada\n"
        "> `notes` dan `items[].line_total`, sehingga angka terlihat lebih baik daripada\n"
        "> kenyataan. Keduanya dilaporkan; kesimpulan memakai mikro.\n"
    )


def daftar_gambar(percobaan: list[Percobaan]) -> str:
    """Daftar gambar yang harus diambil beserta nama berkasnya.

    Nama berkas dibuat dari kode gambar agar penomoran di BAB 4 tidak berubah saat
    gambar ditambah/dihapus.
    """
    gambar = [
        ("g4-1", "Arsitektur sistem (7 crate + alur data)", "bab4/arsitektur.png", "diagram.drawio/draw.io ekspor PNG"),
        ("g4-2", "Skema basis data 8 tabel", "bab4/skema-db.png", "dbdiagram.io atau draw.io"),
        ("g4-3", "Halaman login", "bab4/web-login.png", "otomatis: job CI `tangkapan-layar`"),
        ("g4-4", "Dasbor (angka + antrean tinjauan)", "bab4/web-dasbor.png", "otomatis: job CI `tangkapan-layar`"),
        ("g4-5", "Halaman unggah (jenis & batas berkas)", "bab4/web-unggah.png", "otomatis: job CI `tangkapan-layar`"),
        ("g4-6", "Halaman review: nilai mesin vs final + badge keyakinan", "bab4/web-review.png", "otomatis: job CI (paling penting)"),
        ("g4-7", "Halaman detail + jejak audit", "bab4/web-audit.png", "otomatis: job CI `tangkapan-layar`"),
        ("g4-8", "Antrean ekstraksi di terminal (extract-queue)", "bab4/cli-antrean.png", "screenshot terminal"),
        ("g5-1", "F1 per field (batang)", "bab5/f1-per-field.png", "otomatis: `make bab5-gambar` dari metrics.csv"),
        ("g5-2", "Perbandingan percobaan (batang kelompok)", "bab5/perbandingan.png", "otomatis: `make bab5-gambar` (≥2 percobaan)"),
        ("g5-3", "CER/WER OCR mentah vs preprocessing (E1)", "bab5/ocr-cer.png", "butuh Tesseract"),
        ("g5-4", "Kurva ambang keyakinan vs presisi auto-accept (E6)", "bab5/kalibrasi.png", "dari eval calibrate"),
        ("g5-5", "Skor SUS per responden + garis ambang 70", "bab5/sus.png", "otomatis: `make bab5-gambar` dari eval/d4/sus.csv"),
    ]

    out = ["# Daftar gambar yang harus diambil\n"]
    out.append("Diurutkan sesuai kemunculan di BAB 4 lalu BAB 5. Simpan dengan nama berkas")
    out.append("di kolom ketiga agar tautan di dokumen tidak perlu diubah.\n")
    out.append("| Kode | Isi | Berkas | Cara memperoleh |")
    out.append("|---|---|---|---|")
    for kode, isi, berkas, cara in gambar:
        out.append(f"| {kode} | {isi} | `docs/bab5/gambar/{berkas}` | {cara} |")
    out.append("")
    out.append("Yang **wajib** ada untuk sidang: g4-6 (halaman review), g5-1, g5-2, g5-5.")
    out.append("Sisanya menambah kelengkapan, bukan syarat.")
    out.append("")
    out.append("## Status pengambilan")
    out.append("")
    out.append("| Kode | Ada? | Cara |")
    out.append("|---|---|---|")
    # Status diperiksa dari isi disk, bukan ditulis tangan: daftar gambar yang
    # mengaku "sudah ada" padahal berkasnya hilang lebih berbahaya daripada tidak
    # ada daftar sama sekali.
    for kode, _isi, berkas, cara in gambar:
        ada = "✅" if (ROOT / "docs" / "bab5" / "gambar" / berkas).exists() else "⬜"
        out.append(f"| {kode} | {ada} | {cara} |")
    out.append("")
    out.append("Catatan batas yang harus dinyatakan di teks BAB 4:")
    out.append("")
    out.append("1. Panel \"Dokumen asli\" pada g4-6 tampak kosong karena Chromium headless")
    out.append("   (peramban di CI) tidak punya penampil PDF. Berkasnya sendiri benar: uji e2e")
    out.append("   memastikan `GET /po/:id/document` menjawab 200 berawalan `%PDF`.")
    out.append("2. Dokumen contoh adalah PDF sintetis tanpa font tersemat; teksnya tetap")
    out.append("   terbaca ekstraktor, tetapi bisa tampil sebagai kotak di peramban.")
    out.append("3. OCR/LLM berjalan dalam mode `mock`; angka resmi tetap dari `cargo run -p eval`.")
    return "\n".join(out) + "\n"


def bagian_keterbatasan(percobaan: list[Percobaan]) -> str:
    """Batas jujur — bagian yang paling sering diminta penguji."""
    peringatan = []
    for p in percobaan:
        for w in p.warnings:
            if "mock" in w.lower() and w not in peringatan:
                peringatan.append(w)

    out = ["## Keterbatasan yang harus dinyatakan\n"]
    if peringatan:
        out.append("Peringatan berikut berasal langsung dari manifest percobaan:\n")
        for w in peringatan:
            out.append(f"- {w}")
        out.append("")

    out.extend(
        [
            "Selain itu, batas berikut berlaku terlepas dari hasil angka:\n",
            "1. **Dataset sintetis.** Dokumen dibuat oleh skrip sendiri, sehingga ground truth",
            "   bebas kesalahan anotasi — tetapi juga bebas dari keanehan dokumen nyata",
            "   (stempel miring, tulisan tangan, tabel tidak beraturan).",
            "2. **OCR bergantung pada Tesseract.** Kualitasnya pada tabel PO berbeda jauh antar",
            "   mesin; angka E1 hanya berlaku untuk versi & parameter yang dicatat di manifest.",
            "3. **LLM dapat berhalusinasi.** Validasi V1–V8 menangkap sebagian (aritmatika,",
            "   tanggal, duplikat), bukan semua. Karena itu tidak ada jalur yang langsung",
            "   `approved` tanpa manusia.",
            "4. **Uji pengguna kecil (D4).** Jumlah responden terbatas; hasil SUS bersifat",
            "   indikatif, bukan generalisasi populasi.",
            "5. **Satu pengguna konkuren.** Server demo berjalan di satu mesin; belum diuji",
            "   dengan banyak pengguna serentak.",
        ]
    )
    return "\n".join(out) + "\n"


def tulis_csv_gabungan(percobaan: list[Percobaan], tujuan: Path) -> None:
    """Gabungan metrik seluruh percobaan — satu berkas untuk diolah apa pun (Excel, R)."""
    tujuan.parent.mkdir(parents=True, exist_ok=True)
    with tujuan.open("w", encoding="utf-8", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(
            ["percobaan", "label", "konfigurasi", "dokumen"]
            + METRIC_COLUMNS
        )
        for p in percobaan:
            cfg = p.config
            konfig = f"provider={cfg.get('provider')};prompt={cfg.get('prompt')};ocr={cfg.get('ocr')};model={cfg.get('model')}"
            for b in p.metrik:
                w.writerow(
                    [
                        p.kode,
                        p.label,
                        konfig,
                        p.manifest.get("documents", ""),
                        b.field,
                        b.n,
                        b.tp,
                        b.fp,
                        b.fn,
                        b.tn,
                        f"{b.precision:.4f}",
                        f"{b.recall:.4f}",
                        f"{b.f1:.4f}",
                        "" if b.mean_confidence is None else f"{b.mean_confidence:.4f}",
                    ]
                )


# ---------------------------------------------------------------------------
# Perakitan dokumen
# ---------------------------------------------------------------------------


def susun(base: Path, dst: Path) -> tuple[int, int]:
    """Bangun seluruh bahan. Mengembalikan (jumlah percobaan, jumlah baris metrik)."""
    metrik_utama, manifest_utama = baca_hasil_utama(base)
    percobaan = baca_percobaan(base)
    pratinjau = baca_laporan_pratinjau(base / "report_preview.md")

    dst.mkdir(parents=True, exist_ok=True)

    bagian: list[str] = []
    bagian.append("# Bahan BAB 4–5 (dibangkitkan otomatis)\n")
    bagian.append(
        "> Berkas ini **dibangkitkan** oleh `tools/bab5/susun.py` dari keluaran biner\n"
        "> `eval`. Jangan sunting manual: sunting percobaannya, lalu jalankan ulang\n"
        "> `make bab5`. Setiap tabel mencantumkan berkas asalnya.\n"
    )
    bagian.append(
        "Angka pada dokumen ini berasal dari `metrics.csv` dan `manifest.json`; tidak ada\n"
        "nilai yang diketik tangan.\n"
    )

    # Ringkasan angka utama — yang biasanya dikutip di abstrak.
    if not metrik_utama and pratinjau:
        tp = sum(b.tp for b in pratinjau)
        fp = sum(b.fp for b in pratinjau)
        fn = sum(b.fn for b in pratinjau)
        mikro = 2 * tp / (2 * tp + fp + fn) if (tp + fp + fn) else 0.0
        bagian.append("## Angka kunci\n")
        bagian.append(
            "**Belum ada hasil resmi.** Yang tersedia baru pratinjau Python (baseline "
            f"heuristik, PDF digital): mikro F1 **{mikro:.3f}**. Jalankan `make eval-mock` "
            "di mesin ber-Rust untuk angka resmi; `make bab5` menggantinya otomatis.\n"
        )

    if metrik_utama:
        mikro = None
        tp = sum(b.tp for b in metrik_utama)
        fp = sum(b.fp for b in metrik_utama)
        fn = sum(b.fn for b in metrik_utama)
        if tp + fp + fn:
            mikro = 2 * tp / (2 * tp + fp + fn)
        bagian.append("## Angka kunci\n")
        bagian.append(f"- Mikro F1 keluaran `eval run`: **{fmt(mikro)}**")
        bagian.append(f"- Field diukur: **{len(metrik_utama)}**")
        if manifest_utama:
            dok = manifest_utama.get("documents")
            bagian.append(f"- Dokumen: **{dok}**")
            bagian.append(f"- Percobaan: `{manifest_utama.get('code', '?')}` — {manifest_utama.get('label', '')}")
        bagian.append("")

    bagian.append(tabel_metrik(metrik_utama, "Metrik per field (keluaran eval run)", f"{relatif(base / 'metrics.csv')}"))

    # Pratinjau Python bukan hasil resmi, tetapi berguna sebagai bahan latihan menulis
    # dan untuk memastikan tabelnya sudah benar sebelum percobaan berbiaya dijalankan.
    #
    # Bila hasil resmi sudah ada, pratinjau **dipindahkan ke lampiran** dan disebut
    # sebagai pembanding. Menampilkan dua tabel F1 berdampingan tanpa urutan membuat
    # pembaca (dan penulis sendiri) mudah mengutip yang salah: pratinjau lama tampak
    # lebih baik (1,000 vs 0,917) justru karena ia mengukur 24 PDF digital saja.
    if pratinjau and metrik_utama:
        # Angka pembanding diambil dari berkas pratinjaunya sendiri, bukan diketik di
        # sini: pratinjau bisa dijalankan ulang kapan saja, dan kalimat yang memuat
        # angka lama akan terbaca sebagai hasil padahal bukan.
        ringkas = ringkas_pratinjau(base / "report_preview.md")
        if ringkas:
            mikro_p, dok_p = ringkas
            rincian = f"mengukur {dok_p} PDF digital saja (mikro F1 {fmt(mikro_p)})"
        else:
            rincian = "mengukur PDF digital saja"
        bagian.append(
            "> **Sebagai pembanding, bukan hasil:** mirror Python di `"
            + relatif(base / "report_preview.md")
            + "`\n"
            + f"> {rincian}.\n"
            "> Angka itu **tidak** boleh dikutip sebagai hasil; ia hanya menunjukkan\n"
            "> bahwa dokumen digital yang rapi mudah dibaca. Kesulitan\n"
            "> sesungguhnya ada pada dokumen scan/foto yang membutuhkan OCR — diukur di E1.\n"
        )
    elif pratinjau:
        bagian.append(
            tabel_metrik(
                pratinjau,
                "Bahan latihan — pratinjau Python (BUKAN hasil resmi)",
                f"{relatif(base / 'report_preview.md')}",
            )
        )
        bagian.append(
            "> **Jangan kutip sebagai hasil.** Angka di atas berasal dari mirror Python\n"
            "> (`tools/eval/preview.py`, baseline heuristik pada PDF digital) dan hanya untuk\n"
            "> melatih tabel. Hasil resmi BAB 5 berasal dari `cargo run -p eval`.\n"
            "> Dokumen scan/foto tidak ikut diukur di pratinjau karena membutuhkan Tesseract.\n"
        )

    bagian.append(bagian_metode(metrik_utama or pratinjau, manifest_utama))
    bagian.append(tabel_percobaan(percobaan))
    bagian.append(bagian_lingkungan(percobaan))
    bagian.append(bagian_keterbatasan(percobaan))

    # Bagian penutup ditulis oleh skrip (bukan manual) supaya tetap ada setiap kali
    # dokumen ini dibangkitkan ulang — `make bab5` menimpa seluruh berkas.
    if metrik_utama:
        # Hasil resmi sudah ada: instruksi "mengisi bagian kosong" tidak lagi relevan.
        # Yang dibutuhkan pembaca justru cara memperbarui angka dan apa yang belum diukur.
        bagian.append(
            "---\n\n"
            "## Memperbarui angka ini\n\n"
            "Dokumen ini dibangkitkan ulang dari `eval/` setiap kali `make bab5` dijalankan;\n"
            "jangan sunting tabelnya dengan tangan karena akan tertimpa.\n\n"
            "- Angka resmi: `cargo run -p eval -- run --provider mock --out eval` (atau\n"
            "  provider sungguhan dengan API key).\n"
            "- Bila Tesseract tersedia, jalankan E1 (`make eval-ocr`) agar CER/WER terukur dan\n"
            "  dokumen scan/foto ikut dinilai.\n"
            "- Gambar: `make bab5-gambar` (membaca `eval/metrics.csv` dan `eval/d4/sus.csv`).\n"
        )
    if metrik_utama:
        # Hasil resmi sudah ada: judul "mengisi bagian yang masih kosong" akan
        # bertentangan dengan tabel di atas yang justru sudah terisi. Yang masih
        # kurang adalah percobaan lain (OCR, LLM sungguhan, SUS).
        # Percobaan yang sudah ada disebut ulang di sini: kalau tidak, pembaca bisa
        # mengira E6 juga belum dijalankan hanya karena daftar di bawah menyebut
        # perintahnya. Yang benar-benar kosong: E1 (OCR), E2/E3/E4b (LLM & API key),
        # E5 (validasi), E6b (ketahanan berkas), dan D4 (SUS).
        sudah = ", ".join(f"`{q.kode}`" for q in percobaan)
        judul_penutup = (
            "## Percobaan yang belum dijalankan\n\n"
            "Tabel di atas hanya berisi percobaan yang manifest-nya ada di "
            "`eval/experiments/`.\n"
            f"Yang sudah ada pada dokumen ini: {sudah}. Sisanya masih kosong — dan\n"
            "sebagian pertanyaan skripsi hanya bisa dijawab oleh percobaan itu, bukan\n"
            "oleh angka E0.\n\n"
        )
    else:
        judul_penutup = (
            "## Mengisi bagian yang masih kosong\n\n"
            "Dokumen ini dibangkitkan dari `eval/metrics.csv` dan "
            "`eval/experiments/*/manifest.json`. Selama keduanya belum ada, tabel di atas "
            "kosong — itu **status yang benar**, bukan kesalahan alat.\n\n"
        )
    bagian.append(
        "---\n\n"
        + judul_penutup
        + "Yang bisa dijalankan **sekarang** (tanpa API key):\n\n"
        "```bash\n"
        "make eval-mock        # E0 baseline, provider mock\n"
        "make eval-validate    # E5 validasi aktif vs dimatikan\n"
        "make eval-robust      # E6b ketahanan berkas\n"
        "make bab5             # bangkitkan ulang dokumen ini\n"
        "```\n\n"
        "Yang butuh API key (E2, E3, E4b) dan Tesseract (E1) dijalankan di laptop:\n\n"
        "```bash\n"
        "make eval-prompt eval-model eval-input eval-ocr\n"
        "make bab5\n"
        "```\n\n"
        "Panduan menulis subbab per subbab: "
        "[`docs/11-bahan-bab4-bab5.md`](../11-bahan-bab4-bab5.md).\n"
    )

    (dst / "bab5-bahan.md").write_text("\n".join(bagian), encoding="utf-8")
    (dst / "lampiran-gambar.md").write_text(daftar_gambar(percobaan), encoding="utf-8")
    tulis_csv_gabungan(percobaan, dst / "metrics.csv")

    return len(percobaan), len(metrik_utama)


# ---------------------------------------------------------------------------
# Uji mandiri (dipakai `make verify-all`)
# ---------------------------------------------------------------------------


def _self_test() -> int:
    """Uji parser & hitungan dengan data buatan di memori + folder sementara."""
    import tempfile

    gagal = 0

    def cek(nama: str, syarat: bool, detail: str = "") -> None:
        nonlocal gagal
        if syarat:
            print(f"  ✔ {nama}")
        else:
            gagal += 1
            print(f"  ✘ {nama}{(' — ' + detail) if detail else ''}")

    # 1. Parser CSV: baris rusak dilewati, urutan field mengikuti FIELD_ORDER.
    with tempfile.TemporaryDirectory() as tmp:
        tmp_p = Path(tmp)
        (tmp_p / "metrics.csv").write_text(
            "field,n,tp,fp,fn,tn,precision,recall,f1,mean_confidence\n"
            "items[].qty,10,8,1,1,0,0.8889,0.8889,0.8889,0.91\n"
            "po_number,5,5,0,0,0,1.0000,1.0000,1.0000,0.97\n"
            "rusak,baris,ini,tidak,valid,0,0,0,0,\n",
            encoding="utf-8",
        )
        baris = baca_metrics(tmp_p / "metrics.csv")
        cek("baris rusak dilewati", len(baris) == 2, f"dapat {len(baris)} baris")
        cek("po_number diurutkan lebih dulu", baris[0].field == "po_number", baris[0].field)
        cek("mean_confidence terbaca", abs((baris[1].mean_confidence or 0) - 0.91) < 1e-9)

        # 2. Mikro F1 dihitung dari tabel, bukan dari ringkasan manifest.
        p = Percobaan(kode="E0", label="uji", folder=tmp_p, manifest={"config": {}}, metrik=baris)
        tp, fp, fn = 5 + 8, 0 + 1, 0 + 1
        harap = 2 * tp / (2 * tp + fp + fn)
        cek("mikro F1 dari tabel", abs(p.micro_f1() - harap) < 1e-9, f"dapat {p.micro_f1()}")

        # 2a. Penanda ringkas (E6 dan sejenisnya) dibaca dari report.md percobaan.
        folder_e6 = tmp_p / "e6-calibrate"
        folder_e6.mkdir()
        (folder_e6 / "report.md").write_text(
            "# Percobaan E6 — kalibrasi\n\n"
            "> bab5-ringkas: Sapuan ambang: ambang 0.90 → 12/54 dokumen auto-accept, presisi 100.0%\n",
            encoding="utf-8",
        )
        cek(
            "penanda ringkas terbaca",
            baca_penanda(folder_e6).startswith("Sapuan ambang: ambang 0.90"),
            baca_penanda(folder_e6),
        )
        cek("penanda tidak ada → string kosong", baca_penanda(tmp_p / "tiada") == "")

        # 2b. Ringkasan pratinjau: angka diambil dari berkasnya, bukan diketik di kode.
        (tmp_p / "report_preview.md").write_text(
            "# Pratinjau Evaluasi (mirror Python)\n\n"
            "- Dokumen dievaluasi: **24** (yang teksnya terbaca tanpa OCR)\n\n"
            "**Mikro F1 = 1.000** (precision 1.000, recall 1.000)\n",
            encoding="utf-8",
        )
        ringkas = ringkas_pratinjau(tmp_p / "report_preview.md")
        cek("ringkas pratinjau terbaca", ringkas == (1.0, 24), str(ringkas))
        cek("ringkas pratinjau kosong → None", ringkas_pratinjau(tmp_p / "tiada.md") is None)

        # 3. Folder percobaan kosong → dokumen tetap terbentuk dengan status jelas.
        (tmp_p / "experiments").mkdir()
        jumlah, metrik_n = susun(tmp_p, tmp_p / "keluar")
        dok = (tmp_p / "keluar" / "bab5-bahan.md").read_text(encoding="utf-8")
        cek("percobaan kosong tidak menggagalkan", jumlah == 0)
        cek(
            "status belum dijalankan jelas",
            ("Belum ada `experiments/" in dok)
            and ("Belum ada data" in dok or "Sumber:" in dok),
            dok[:200],
        )
        cek("gambar wajib tercantum", "g4-6" in (tmp_p / "keluar" / "lampiran-gambar.md").read_text(encoding="utf-8"))

        # 4. Manifest lengkap → tabel rekap memuat kode & konfigurasi.
        exp = tmp_p / "experiments" / "E2-2026"
        exp.mkdir(parents=True)
        (exp / "manifest.json").write_text(
            json.dumps(
                {
                    "code": "E2",
                    "label": "prompt v1 vs v2",
                    "started_at": "2026-12-03T10:00:00+07:00",
                    "finished_at": "2026-12-03T10:05:00+07:00",
                    "dataset": "data/synthetic/documents",
                    "documents": 24,
                    "config": {"provider": "openai", "prompt": "v2", "ocr": "mock", "model": "gpt-4o-mini", "mode": "real"},
                    "environment": {
                        "os": "linux",
                        "tesseract_available": False,
                        "poppler_available": True,
                        "prompt_version": "v2",
                        "app_version": "0.1.0",
                    },
                    "result": {"documents": 24, "exact_rate": 0.5, "auto_accept_total": 10, "auto_accept_wrong": 1},
                    "warnings": ["provider mock: angka bukan dari model sungguhan"],
                }
            ),
            encoding="utf-8",
        )
        (exp / "metrics.csv").write_text(
            "field,n,tp,fp,fn,tn,precision,recall,f1,mean_confidence\n"
            "total_amount,24,24,0,0,0,1.0,1.0,1.0,0.95\n",
            encoding="utf-8",
        )
        jumlah, _ = susun(tmp_p, tmp_p / "keluar2")
        dok2 = (tmp_p / "keluar2" / "bab5-bahan.md").read_text(encoding="utf-8")
        # Bentuk keluaran biner `eval` (tanpa kolom `percobaan`) harus terbaca.
        bin_csv = tmp_p / "biner" / "metrics.csv"
        bin_csv.parent.mkdir(parents=True, exist_ok=True)
        bin_csv.write_text(
            "field,n,tp,fp,fn,tn,precision,recall,f1,mean_confidence\n"
            "po_date,54,50,1,3,0,0.9804,0.9259,0.9524,0.9100\n",
            encoding="utf-8",
        )
        baris_biner = baca_metrics(bin_csv)
        cek("metrics biner (tanpa kolom percobaan) terbaca", len(baris_biner) == 1)

        # Cadangan mikro F1 dari manifest saat tabel field tidak tersedia.
        p_manifest = Percobaan(
            kode="E0",
            label="uji",
            folder=tmp_p,
            manifest={"result": {"f1_micro": 0.9173}},
        )
        cek("mikro F1 jatuh ke manifest", abs(p_manifest.micro_f1() - 0.9173) < 1e-9)
        p_tabel = Percobaan(
            kode="E0",
            label="uji",
            folder=tmp_p,
            manifest={"result": {"f1_micro": 0.0}},
            metrik=[Baris("po_date", 10, 5, 0, 5, 0, 1.0, 0.5, 0.6667, None)],
        )
        cek("mikro F1 dihitung dari tabel bila ada", abs(p_tabel.micro_f1() - 0.6667) < 1e-3)

        cek("percobaan terbaca", jumlah == 1)
        cek("kode & konfigurasi di rekap", "`E2`" in dok2 and "gpt-4o-mini" in dok2)
        cek("auto-accept salah ditandai", "⚠" in dok2)
        cek("peringatan mock terbawa", "provider mock" in dok2)
        csv_isi = (tmp_p / "keluar2" / "metrics.csv").read_text(encoding="utf-8")
        cek("CSV gabungan berisi baris", "E2" in csv_isi and "total_amount" in csv_isi)

    print()
    if gagal == 0:
        print("✔ self-test lulus (susun bahan BAB 5)")
        return 0
    print(f"✘ {gagal} pemeriksaan gagal")
    return 1


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Susun bahan BAB 4–5 dari keluaran eval")
    ap.add_argument(
        "--out",
        default="eval",
        help="folder keluaran eval (berisi metrics.csv & experiments/); default: eval",
    )
    ap.add_argument("--dst", default="docs/bab5", help="folder tujuan; default: docs/bab5")
    ap.add_argument("--self-test", action="store_true", help="uji parser tanpa berkas nyata")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()

    base = Path(args.out)
    if not base.is_absolute():
        base = ROOT / base
    dst = Path(args.dst)
    if not dst.is_absolute():
        dst = ROOT / dst

    jumlah, metrik_n = susun(base, dst)

    print(f"percobaan terbaca : {jumlah}")
    print(f"baris metrik      : {metrik_n}")
    print(f"bahan             : {dst / 'bab5-bahan.md'}")
    print(f"daftar gambar     : {dst / 'lampiran-gambar.md'}")
    print(f"csv gabungan      : {dst / 'metrics.csv'}")

    if jumlah == 0 and metrik_n == 0:
        print(
            "\n⚠ belum ada hasil eval. Jalankan lebih dulu, misalnya:\n"
            "    make eval-mock          # E0 baseline (tanpa API key)\n"
            "    cargo run -p eval -- compare --prompts v1,v2 --provider mock",
            file=sys.stderr,
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
