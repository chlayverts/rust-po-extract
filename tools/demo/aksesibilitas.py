#!/usr/bin/env python3
"""Periksa aksesibilitas halaman web dengan **axe-core** (WCAG 2.0/2.1 A & AA).

## Mengapa ini ada

Seluruh uji lain memeriksa apakah halaman **benar** (data tampil, form menolak input salah).
Tidak ada yang memeriksa apakah halaman bisa **dipakai** oleh orang yang memakai pembaca layar,
hanya memakai papan tunas, atau tidak bisa membedakan hijau dan merah. Untuk aplikasi instansi,
itu bukan kemewahan: ada kewajiban layanan publik yang inklusif, dan operator pengadaan sering
bekerja bertahun-tahun dengan satu monitor kecil dan pembesaran teks.

axe-core memeriksa hal-hal yang bisa diperiksa mesin: teks alternatif gambar, label formulir,
kontras warna, peran ARIA, urutan judul, bahasa halaman. Yang **tidak** bisa diperiksa mesin:
apakah alurnya masuk akal. Jadi hasil hijau di sini bukan bukti "sudah aksesibel", melainkan
bukti "tidak ada pelanggaran yang bisa dideteksi otomatis" — perbedaan itu ditulis juga di
`docs/06`.

## Hubungan dengan skrip lain

Server dinyalakan dan login dilakukan dengan cara yang sama seperti
`tools/demo/tangkapan_layar.py`; fungsi bantuannya diimpor dari sana supaya tidak ada dua
versi cara menyalakan aplikasi yang bisa berbeda diam-diam.

## Pemakaian

    python3 tools/demo/aksesibilitas.py                     # nyalakan server sendiri
    python3 tools/demo/aksesibilitas.py --base http://127.0.0.1:3212
    python3 tools/demo/aksesibilitas.py --self-test         # tanpa peramban/server

Keluar dengan kode 1 bila ada pelanggaran berdampak `serious` atau `critical`.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import tangkapan_layar as tl  # noqa: E402  (butuh sys.path di atas)

# Aturan yang diminta: WCAG 2.0 A/AA + 2.1 A/AA. Menambahkan `best-practice` membuat hasil
# penuh aturan gaya (mis. "heading harus berurutan") yang bukan kegagalan WCAG, sehingga
# laporan berisiko diabaikan karena terlalu berisik.
TAG_WCAG = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]

# Dampak yang memblokir. `moderate` dan `minor` dilaporkan tetapi tidak menggagalkan:
# keduanya sering berupa saran (mis. "landmark region"), bukan halangan bagi pengguna.
DAMPAK_MEMBLOKIR = {"serious", "critical"}


def ringkas_pelanggaran(pelanggaran: list[dict]) -> list[dict]:
    """Ringkas keluaran axe menjadi satu baris per aturan.

    axe mengembalikan satu entri per aturan yang dilanggar, dengan daftar `nodes`.
    Yang penting bagi pembaca laporan bukan 40 simpul, melainkan: aturan apa, seberapa
    parah, dan berapa elemen terkena.
    """
    ringkas = []
    for p in pelanggaran:
        simpul = p.get("nodes") or []
        contoh = []
        for n in simpul[:3]:
            target = n.get("target") or []
            if target:
                contoh.append(str(target[0]))
        ringkas.append(
            {
                "id": p.get("id", "?"),
                "dampak": p.get("impact") or "unknown",
                "aturan": (p.get("help") or "").strip(),
                "jumlah_simpul": len(simpul),
                "contoh_elemen": contoh,
            }
        )
    return sorted(ringkas, key=lambda r: (r["dampak"] not in DAMPAK_MEMBLOKIR, r["id"]))


def putusan(ringkasan: list[dict]) -> tuple[bool, dict]:
    """Putuskan lulus/gagal beserta hitungan per dampak."""
    hitung = {d: 0 for d in ("critical", "serious", "moderate", "minor", "unknown")}
    for r in ringkasan:
        hitung[r["dampak"]] = hitung.get(r["dampak"], 0) + 1
    memblokir = hitung["critical"] + hitung["serious"]
    return memblokir == 0, hitung


def _cetak_tabel(judul: str, ringkasan: list[dict]) -> None:
    print(f"\n{judul}")
    if not ringkasan:
        print("  (tidak ada pelanggaran)")
        return
    print(f"  {'aturan':<28} {'dampak':<10} {'elemen':>7}  keterangan")
    for r in ringkasan:
        print(f"  {r['id']:<28} {r['dampak']:<10} {r['jumlah_simpul']:>7}  {r['aturan']}")
        for c in r["contoh_elemen"]:
            print(f"  {'':<28} {'':<10} {'':>7}  ↳ {c}")


def _self_test() -> int:
    """Uji bagian yang tidak butuh peramban: peringkasan & ambang putusan."""

    def cek(nama: str, syarat: bool, detail: str = "") -> None:
        tanda = "✔" if syarat else "✘"
        print(f"  {tanda} {nama}" + (f" — {detail}" if detail and not syarat else ""))
        if not syarat:
            raise SystemExit(1)

    contoh_axe = [
        {
            "id": "image-alt",
            "impact": "critical",
            "help": "Images must have alternate text",
            "nodes": [{"target": ["img.hero"]}, {"target": [".logo"]}],
        },
        {
            "id": "region",
            "impact": "moderate",
            "help": "All page content should be contained by landmarks",
            "nodes": [{"target": ["main"]}],
        },
        {"id": "tanpa-simpul", "impact": "minor", "help": "", "nodes": []},
    ]
    r = ringkas_pelanggaran(contoh_axe)
    cek("jumlah aturan diringkas", len(r) == 3, str(len(r)))
    cek(
        "dampak memblokir diurutkan lebih dulu",
        r[0]["id"] == "image-alt",
        f"pertama={r[0]['id']}",
    )
    cek("jumlah simpul dihitung", r[0]["jumlah_simpul"] == 2, str(r[0]["jumlah_simpul"]))
    cek("contoh elemen diambil dari target", r[0]["contoh_elemen"] == ["img.hero", ".logo"])
    cek("aturan tanpa simpul tidak menggagalkan peringkasan", r[-1]["jumlah_simpul"] == 0)

    lulus, hitung = putusan(r)
    cek("critical menggagalkan putusan", not lulus)
    cek("hitungan per dampak", hitung["critical"] == 1 and hitung["minor"] == 1, str(hitung))

    lulus2, _ = putusan(ringkas_pelanggaran(contoh_axe[1:]))
    cek("moderate & minor tidak menggagalkan", lulus2)

    cek("daftar kosong = lulus", putusan([])[0])
    cek("tag WCAG mencakup 2.0 dan 2.1", TAG_WCAG == ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])

    # Pemilih halaman: id PO diambil dari halaman daftar, bukan ditebak.
    html = '<a href="/po/7/review">a</a><a href="/po/7/review">b</a><a href="/po/3/review">c</a>'
    cek("id PO pertama terbaca", tl.cari_po_id(html) == 7, str(tl.cari_po_id(html)))
    cek("daftar id tanpa duplikat", tl.cari_semua_po_id(html) == [7, 3], str(tl.cari_semua_po_id(html)))

    print("\n✔ self-test aksesibilitas lulus (tanpa peramban)")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Periksa aksesibilitas (axe-core) halaman web")
    ap.add_argument("--base", default=None, help="URL server yang sudah berjalan (opsional)")
    ap.add_argument(
        "--keluar",
        default="docs/bab5/aksesibilitas.json",
        help="berkas laporan JSON",
    )
    ap.add_argument("--self-test", action="store_true", help="uji bagian non-peramban")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()

    try:
        from axe_playwright_python.sync_playwright import Axe
        from playwright.sync_api import sync_playwright
    except ImportError as e:  # pragma: no cover - pesan harus jelas, bukan stack trace
        print(
            f"✘ pustaka peramban tidak tersedia ({e}).\n"
            "  Pasang dengan: pip install -r tools/requirements-a11y.txt "
            "&& python3 -m playwright install --with-deps chromium",
            file=sys.stderr,
        )
        return 2

    keluar = Path(args.keluar)
    if not keluar.is_absolute():
        keluar = ROOT / keluar

    base = args.base or f"http://127.0.0.1:{os.environ.get('PORT_A11Y', '3212')}"
    base = base.rstrip("/")

    proses: subprocess.Popen | None = None
    try:
        if not args.base:
            app = ROOT / "target" / "debug" / "po-app"
            if not app.exists():
                print("… membangun biner po-app")
                hasil = tl.jalankan(["cargo", "build", "-p", "po-app", "--bin", "po-app"])
                if hasil.returncode != 0:
                    print(hasil.stderr[-3000:], file=sys.stderr)
                    return 1

            bind = os.environ.get("BIND_ADDR", "127.0.0.1:3212")
            env = {"BIND_ADDR": bind}
            db_url = os.environ.get("DATABASE_URL")
            if db_url:
                for langkah in (["migrate"], ["seed"]):
                    r = tl.jalankan([str(app), *langkah], env)
                    if r.returncode != 0:
                        print(f"⚠ {' '.join(langkah)} gagal: {r.stderr[-500:]}")
                sandi = os.environ.get("PO_PASSWORD", "")
                if sandi:
                    tl.jalankan(
                        [
                            str(app),
                            "create-user",
                            "--email",
                            "admin@pengadaan.local",
                            "--name",
                            "Administrator",
                            "--role",
                            "admin",
                            "--password",
                            sandi,
                        ],
                        env,
                    )
            proses = subprocess.Popen(
                [str(app), "serve"],
                cwd=ROOT,
                env={**os.environ, **env},
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )

        if not tl.tunggu_server(base):
            print(f"✘ server tidak menjawab di {base}", file=sys.stderr)
            return 1

        axe = Axe()
        halaman_hasil = []
        with sync_playwright() as pw:
            browser = pw.chromium.launch(args=["--no-sandbox"])
            context = browser.new_context(locale="id-ID", viewport={"width": 1280, "height": 900})
            page = context.new_page()

            # Halaman publik lebih dulu — inilah yang dilihat pengguna sebelum punya sesi.
            publik = ["/login"]
            internal: list[str] = []

            sandi = os.environ.get("PO_PASSWORD", "")
            if sandi:
                page.goto(f"{base}/login", wait_until="networkidle")
                page.fill("input[name=email]", "admin@pengadaan.local")
                page.fill("input[name=password]", sandi)
                # Dibatasi ke formulir login: header punya <form action="/logout"> dengan
                # tombol submit yang lebih dulu ada di DOM.
                page.click('form[action="/login"] button[type=submit]')
                page.wait_for_load_state("networkidle")

                cek_sesi = page.request.get(f"{base}/po")
                if "/login" in page.url or cek_sesi.status >= 300:
                    print(
                        f"✘ login gagal (URL={page.url}, GET /po={cek_sesi.status}); "
                        "periksa PO_PASSWORD",
                        file=sys.stderr,
                    )
                    return 1

                internal = ["/", "/upload", "/po"]
                daftar = page.request.get(f"{base}/po")
                po_id = tl.cari_po_id(daftar.text())
                if po_id is not None:
                    internal += [f"/po/{po_id}/review", f"/po/{po_id}"]
                else:
                    print("⚠ tidak ada PO di daftar; halaman review/detail dilewati")
            else:
                print("⚠ PO_PASSWORD kosong: hanya halaman publik yang diperiksa")

            for jalur in publik + internal:
                page.goto(f"{base}{jalur}", wait_until="networkidle")
                try:
                    hasil = axe.run(
                        page,
                        options={"runOnly": {"type": "tag", "values": TAG_WCAG}},
                    )
                    pelanggaran = (hasil.response or {}).get("violations", [])
                except Exception as e:  # noqa: BLE001
                    print(f"✘ axe gagal di {jalur}: {e}", file=sys.stderr)
                    return 1

                ringkasan = ringkas_pelanggaran(pelanggaran)
                _cetak_tabel(f"{jalur}", ringkasan)
                lulus, hitung = putusan(ringkasan)
                halaman_hasil.append(
                    {
                        "jalur": jalur,
                        "lulus": lulus,
                        "hitungan": hitung,
                        "ringkasan": ringkasan,
                    }
                )

            context.close()
            browser.close()

        gagal = [h for h in halaman_hasil if not h["lulus"]]
        total_aturan = sum(len(h["ringkasan"]) for h in halaman_hasil)

        laporan = {
            "alat": "axe-core (via axe-playwright-python)",
            "tag_wcag": TAG_WCAG,
            "dampak_memblokir": sorted(DAMPAK_MEMBLOKIR),
            "jumlah_halaman": len(halaman_hasil),
            "jumlah_aturan_dilanggar": total_aturan,
            "halaman": halaman_hasil,
        }
        keluar.parent.mkdir(parents=True, exist_ok=True)
        keluar.write_text(json.dumps(laporan, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        print(
            f"\n{len(halaman_hasil)} halaman · {total_aturan} aturan dilanggar · "
            f"laporan: {keluar.relative_to(ROOT) if keluar.is_relative_to(ROOT) else keluar}"
        )
        if gagal:
            daftar = ", ".join(h["jalur"] for h in gagal)
            print(
                f"✘ {len(gagal)} halaman punya pelanggaran serious/critical: {daftar}",
                file=sys.stderr,
            )
            tl.anotasi(
                "aksesibilitas",
                f"{len(gagal)} halaman melanggar aturan berdampak serious/critical: {daftar}",
                "error",
            )
            return 1

        print("✔ tidak ada pelanggaran serious/critical (WCAG 2.0/2.1 A & AA)")
        return 0
    finally:
        if proses is not None:
            proses.terminate()
            try:
                proses.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proses.kill()


if __name__ == "__main__":
    sys.exit(main())
