#!/usr/bin/env python3
"""Ambil tangkapan layar halaman web untuk lampiran skripsi (BAB 4).

## Mengapa skrip ini ada

Gambar di BAB 4 harus berasal dari sistem yang benar-benar berjalan, bukan mockup.
Skrip ini menyalakan `po-app serve`, mengisi data contoh, lalu memfoto halaman dengan
Chromium headless (Playwright). Hasilnya PNG siap tempel — dan karena dijalankan di CI
dari commit tertentu, setiap gambar bisa ditelusuri asalnya.

## Yang diambil (dan mengapa)

| Berkas (di `docs/bab5/gambar/bab4/`) | Halaman | Alasan ada di skripsi |
|---|---|---|
| `web-login.png` (g4-3) | `/login` | bukti autentikasi + pesan seragam (tidak membocorkan akun) |
| `web-dasbor.png` (g4-4) | `/` | ringkasan angka & antrean tinjauan |
| `web-unggah.png` (g4-5) | `/upload` | batas ukuran, jenis berkas, nama simpan = hash |
| `web-review.png` (g4-6) | `/po/:id/review` | **inti**: nilai mesin vs final + badge keyakinan |
| `web-audit.png` (g4-7) | `/po/:id` | jejak audit setelah koreksi |
| `web-*-ponsel.png` | halaman yang sama @ 390 px | bukti responsif: tabel tidak melebarkan halaman |

Gambar ponsel memakai **viewport yang sama sekali berbeda**, bukan sekadar halaman yang
sama diperkecil: yang diperiksa adalah apakah `.tbl` (7–9 kolom) berhenti melebarkan
halaman. Tanpa gambar ini, klaim "sudah responsif" hanya bisa dipercaya, bukan diperiksa —
padahal sebelumnya tabel memang melebarkan halaman di layar 375 px.

## Batasan yang harus disebut di skripsi

Data berasal dari `db/seed.sql` + satu dokumen dataset sintetis yang diunggah lewat
formulir dan diekstraksi lewat `extract-queue`, bukan PO nyata. Label waktu di
halaman akan menunjukkan waktu pengambilan gambar; itu wajar dan tidak perlu disunting.

Pemakaian:
    python3 tools/demo/tangkapan_layar.py --keluar docs/bab5/gambar
    python3 tools/demo/tangkapan_layar.py --self-test     # tanpa peramban/server
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Ukuran viewport: 1280x900 cukup untuk desktop dan tetap terbaca saat diperkecil
# di halaman A4. Diambil penuh (full_page) agar tabel item yang panjang tidak terpotong.
VIEWPORT = {"width": 1280, "height": 900}

# Viewport ponsel. 390x844 = iPhone 14/15 (CSS px), lebar paling umum untuk memeriksa
# tata letak. Lebih sempit (320) akan menguji hal yang tidak dipakai siapa pun hari ini.
VIEWPORT_PONSEL = {"width": 390, "height": 844}

# Halaman yang juga difoto di ponsel. Tidak semua: yang dipilih adalah halaman bertabel
# lebar (`.tbl`) — di situlah masalah responsif benar-benar muncul.
PONSEL = {
    "dasbor_ponsel": ("web-dasbor-ponsel.png", "/"),
    "review_ponsel": ("web-review-ponsel.png", None),  # jalur diisi setelah id PO diketahui
}

# Nama berkas mengikuti `docs/bab5/lampiran-gambar.md` (g4-3 … g4-7). Dulu skrip ini
# menulis ke `docs/bab5/gambar/` sehingga gambar yang dihasilkan tidak pernah cocok
# dengan jalur yang dirujuk dokumen. Sekarang ditulis ke tempat yang dirujuk.
GAMBAR = {
    "login": "web-login.png",
    "dasbor": "web-dasbor.png",
    "unggah": "web-unggah.png",
    "review": "web-review.png",
    "audit": "web-audit.png",
}


def tunggu_server(base: str, batas_detik: int = 90) -> bool:
    """Tunggu `/healthz` menjawab. Tanpa ini, tangkapan layar pertama akan kosong."""
    for _ in range(batas_detik * 2):
        try:
            with urllib.request.urlopen(f"{base}/healthz", timeout=2) as resp:
                if resp.status == 200:
                    return True
        except (urllib.error.URLError, ConnectionError, OSError):
            time.sleep(0.5)
    return False


def anotasi(nama: str, pesan: str, jenis: str = "notice") -> None:
    """Tulis anotasi GitHub agar ringkasan langkah CI terbaca dari API.

    Log mentah job tidak selalu dapat diunduh dari luar; anotasi selalu bisa dibaca
    lewat `GET /check-runs/{id}/annotations`. Karena itu setiap kegagalan yang penting
    dilaporkan di sini, bukan hanya dicetak ke stdout yang tidak terlihat.
    """
    pesan = pesan.replace("\n", " ")[:900]
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::{jenis} title={nama}::{pesan}", flush=True)
    else:
        print(f"[{jenis}] {nama}: {pesan}", flush=True)


def jalankan(perintah: list[str], env: dict | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        perintah,
        cwd=ROOT,
        env={**os.environ, **(env or {})},
        capture_output=True,
        text=True,
    )


def cari_po_id(html: str) -> int | None:
    """Ambil id PO pertama dari tautan review di halaman daftar."""
    m = re.search(r"/po/(\d+)/review", html)
    return int(m.group(1)) if m else None


def cari_semua_po_id(html: str) -> list[int]:
    """Semua id PO di halaman daftar, urut seperti tampil (tanpa duplikat)."""
    hasil: list[int] = []
    for m in re.finditer(r"/po/(\d+)/review", html):
        v = int(m.group(1))
        if v not in hasil:
            hasil.append(v)
    return hasil


def cek_lebar(jalankan_js) -> dict:
    """Ukur apakah halaman melebar melewati viewport.

    `jalankan_js` adalah pemanggil `page.evaluate` — dipisah begini supaya perhitungannya
    dapat diuji tanpa peramban (`_self_test`).

    Yang diperiksa dua hal, karena keduanya berbeda masalah:
    - `scrollWidth` halaman > viewport → **halaman** yang melebar, pengguna harus
      menggeser seluruh halaman ke samping (gejala lama sebelum `.tbl` diberi
      `min-width` + wadah bergulir).
    - `tbl` → lebar tabel; bila lebih besar dari viewport tetapi halaman tidak melebar,
      tabelnya sudah benar: ia bergulir **di dalam kartunya sendiri**.
    """
    hasil = jalankan_js(
        """() => {
            const de = document.documentElement;
            const tbl = document.querySelector('.tbl');
            return {
                scroll: de.scrollWidth,
                client: de.clientWidth,
                tbl: tbl ? Math.round(tbl.getBoundingClientRect().width) : 0,
            };
        }"""
    )
    scroll = int(hasil.get("scroll") or 0)
    client = int(hasil.get("client") or 0)
    tbl = int(hasil.get("tbl") or 0)
    return {"scroll": scroll, "client": client, "tbl": tbl, "melebar": scroll > client}


def ambil(base: str, keluar: Path, app: Path) -> int:
    """Ambil seluruh tangkapan layar. Mengembalikan jumlah berkas yang berhasil."""
    from playwright.sync_api import sync_playwright  # impor lokal: self-test tidak butuh

    keluar.mkdir(parents=True, exist_ok=True)
    berhasil = 0
    catatan: list[str] = []

    with sync_playwright() as p:
        browser = p.chromium.launch(args=["--no-sandbox"])
        context = browser.new_context(viewport=VIEWPORT, locale="id-ID")
        page = context.new_page()
        # Halaman ponsel dibuat dalam konteks terpisah **setelah** login, dengan cookie
        # yang diwarisi dari konteks desktop (lihat `storage_state` di bawah).
        page_ponsel = None

        def foto(nama: str, jalur: str, keterangan: str, halaman=None, ukur: bool = False) -> bool:
            nonlocal berhasil
            halaman = halaman or page
            url = f"{base}{jalur}"
            try:
                resp = halaman.goto(url, wait_until="networkidle", timeout=30_000)
                kode = resp.status if resp else 0
                # "/" dirapikan: `http://host/` vs `http://host` bukan pengalihan.
                if halaman.url.rstrip("/") != url.rstrip("/"):
                    # Terjadi bila sesi kedaluwarsa: yang difoto adalah /login, bukan
                    # halaman yang diminta. Lebih baik gagal terang-terangan daripada
                    # menghasilkan gambar yang salah tempel di skripsi.
                    catatan.append(f"✘ {nama:<22} dialihkan ke {halaman.url} (sesi tidak aktif)")
                    return False
                # Pratinjau dokumen adalah <iframe> berisi PDF. Chromium headless tanpa
                # antarmuka tidak punya penampil PDF, jadi bingkai itu kosong dan gambar
                # akan tampak "rusak" padahal aplikasinya benar. `print-to-pdf` tidak
                # dipakai karena hasilnya PDF, bukan PNG.
                if nama == GAMBAR["review"]:
                    halaman.wait_for_timeout(1500)  # iframe `loading=lazy` sempat memuat
                if ukur:
                    # Diukur **sebelum** memotret: bila halaman melebar, gambarnya akan
                    # terlihat "benar" bagi mata yang tidak mengukur, dan itulah cara
                    # masalah responsif lolos berkali-kali.
                    lebar = cek_lebar(halaman.evaluate)
                    if lebar["melebar"]:
                        anotasi(
                            "tata letak ponsel melebar",
                            f"{jalur}: halaman {lebar['scroll']}px pada viewport "
                            f"{lebar['client']}px — pengguna harus menggeser halaman ke samping",
                            "warning",
                        )
                        catatan.append(
                            f"⚠ {nama:<22} halaman melebar {lebar['scroll']}>{lebar['client']}px"
                        )
                    else:
                        tambahan = f", tabel {lebar['tbl']}px bergulir sendiri" if lebar["tbl"] else ""
                        catatan.append(
                            f"  {nama:<22} lebar {lebar['scroll']}px ≤ {lebar['client']}px{tambahan}"
                        )
                tujuan = keluar / "bab4" / nama
                tujuan.parent.mkdir(parents=True, exist_ok=True)
                halaman.screenshot(path=str(tujuan), full_page=True)
                berhasil += 1
                catatan.append(f"✔ {nama:<22} HTTP {kode}  {keterangan}")
                return True
            except Exception as e:  # noqa: BLE001 — galat apa pun dicatat, tidak menghentikan
                catatan.append(f"✘ {nama:<22} gagal: {e}")
                return False

        # --- halaman publik -------------------------------------------------
        foto(GAMBAR["login"], "/login", "halaman masuk")

        # --- masuk sebagai admin dari seed -----------------------------------
        # Akun seed memakai kata sandi placeholder, jadi akun nyata dibuat lebih dulu
        # oleh pemanggil (`create-user`). Di sini cukup mengisi formulir.
        sandi = os.environ.get("PO_PASSWORD", "")
        if sandi:
            page.goto(f"{base}/login", wait_until="networkidle")
            page.fill("input[name=email]", "admin@pengadaan.local")
            page.fill("input[name=password]", sandi)
            # Selector **wajib dibatasi ke formulir login**. Setiap halaman punya
            # <form action="/logout"><button type="submit">Keluar</button></form> di
            # header, dan tombol itu lebih dulu muncul di DOM. `button[type=submit]`
            # yang polos karena itu menekan "Keluar" — login "berhasil" tetapi sesi
            # langsung berakhir, lalu semua halaman berikutnya dialihkan ke /login.
            page.click('form[action="/login"] button[type=submit]')
            page.wait_for_load_state("networkidle")

            # Verifikasi sesi lewat permintaan yang memang butuh login, bukan lewat
            # teks halaman: /po tanpa sesi menjawab 3xx ke /login.
            cek_sesi = page.request.get(f"{base}/po")
            if "/login" in page.url or cek_sesi.status >= 300:
                catatan.append(
                    f"✘ login gagal (URL={page.url}, /po={cek_sesi.status}); periksa PO_PASSWORD"
                )
                anotasi(
                    "login gagal",
                    f"halaman={page.url}, GET /po={cek_sesi.status}. Sesi tidak aktif, "
                    "gambar internal tidak akan terbuka.",
                    "warning",
                )
            else:
                catatan.append(f"• masuk sebagai admin (GET /po={cek_sesi.status})")
                # Konteks ponsel dibuat setelah login dan mewarisi cookie lewat
                # `storage_state`; tanpa itu, gambar ponsel akan menampilkan halaman
                # login dan "bukti responsif" justru tidak memuat tabel sama sekali.
                try:
                    ponsel_context = browser.new_context(
                        viewport=VIEWPORT_PONSEL,
                        locale="id-ID",
                        is_mobile=True,
                        device_scale_factor=2,
                        storage_state=context.storage_state(),
                    )
                    page_ponsel = ponsel_context.new_page()
                    catatan.append("• konteks ponsel dibuat dengan sesi yang sama")
                except Exception as e:  # noqa: BLE001
                    catatan.append(f"⚠ konteks ponsel gagal dibuat: {e}")
        else:
            catatan.append("⚠ PO_PASSWORD kosong: halaman internal kemungkinan dialihkan ke /login")

        # --- halaman internal ------------------------------------------------
        foto(GAMBAR["unggah"], "/upload", "halaman unggah")

        # --- unggah satu PO sintetis supaya review/audit punya isi -------------
        # Berkasnya PDF digital (text layer), jadi pipeline tidak perlu Tesseract.
        pdf = ROOT / "data" / "synthetic" / "documents" / "PO-0001" / "source.pdf"
        if pdf.exists():
            try:
                page.goto(f"{base}/upload", wait_until="networkidle")
                page.set_input_files("input[name=file]", str(pdf))
                # Sama seperti login: batasi ke formulir unggah.
                page.click('form[action="/upload"] button[type=submit]')
                page.wait_for_load_state("networkidle")
                catatan.append("• dokumen uji diunggah lewat formulir")
                isi_halaman = page.content()
                if "Berkas diterima" not in isi_halaman and "hash" not in isi_halaman.lower():
                    anotasi(
                        "unggah tidak terkonfirmasi",
                        f"setelah unggah, halaman tidak memuat konfirmasi; URL={page.url}; "
                        f"cuplikan={isi_halaman[:200]}",
                        "warning",
                    )

                # Proses antrean dengan biner yang sama (bukan memanggil handler internal):
                # inilah jalur yang benar-benar dipakai operator.
                r = jalankan([str(app), "extract-queue"])
                ringkas = [ln for ln in r.stdout.splitlines() if ln.strip()][-1:]
                catatan.append(f"• extract-queue: {' / '.join(ringkas) or '(tanpa keluaran)'}")
                if r.returncode != 0:
                    catatan.append(f"⚠ extract-queue gagal: {r.stderr[-300:]}")
                    anotasi("extract-queue gagal", r.stderr[-800:] or r.stdout[-800:], "warning")
                anotasi("extract-queue", f"keluar {r.returncode}: {r.stdout[-500:]}")
            except Exception as e:  # noqa: BLE001
                catatan.append(f"⚠ unggah dokumen uji gagal: {e}")
        else:
            catatan.append(
                "⚠ data/synthetic tidak ada: jalankan `make dataset` agar halaman review berisi"
            )

        # --- dasbor & antrean ------------------------------------------------
        # Difoto **setelah** unggah + extract-queue. Kalau difoto lebih dulu, angka
        # "diterima otomatis" masih 0 dan antrean belum memuat PO hasil ekstraksi —
        # gambar yang benar tetapi menceritakan hal yang salah.
        foto(GAMBAR["dasbor"], "/", "dasbor: angka & antrean setelah ekstraksi")
        if page_ponsel is not None:
            foto(
                PONSEL["dasbor_ponsel"][0],
                PONSEL["dasbor_ponsel"][1],
                "dasbor @390px (tabel 9 kolom)",
                halaman=page_ponsel,
                ukur=True,
            )

        # --- halaman review & audit: butuh id PO -----------------------------
        # Daftar diurutkan `po_date DESC, id DESC`, jadi PO hasil ekstraksi belum tentu
        # yang pertama. Memilih "yang pertama" pernah menghasilkan gambar halaman review
        # tanpa berkas sumber dan tanpa nilai mesin. Karena itu: pilih PO pertama yang
        # **benar-benar punya dokumen** (`/po/:id/document` → 200).
        page.goto(f"{base}/po", wait_until="networkidle")
        kandidat = cari_semua_po_id(page.content())
        anotasi("kandidat PO di /po", f"{len(kandidat)} kandidat: {kandidat[:10]}")
        po_id = None
        for kandidat_id in kandidat:
            try:
                r = page.request.get(f"{base}/po/{kandidat_id}/document")
                if r.status == 200:
                    po_id = kandidat_id
                    break
            except Exception:  # noqa: BLE001
                continue
        if po_id is None and kandidat:
            # Jangan diam-diam memakai PO tanpa berkas: gambar seperti itu pernah lolos
            # ke repo dan menampilkan "tidak ada nilai mesin" untuk semua field.
            po_id = kandidat[0]
            catatan.append(
                "⚠ tidak ada PO dengan dokumen; memakai PO pertama (gambar tidak layak dipakai)"
            )
            anotasi(
                "PO tanpa dokumen",
                "tidak ada PO yang menjawab 200 di /po/:id/document; kemungkinan unggah atau "
                "extract-queue gagal. Gambar yang dihasilkan tidak boleh dipakai di skripsi.",
                "warning",
            )

        if po_id:
            # Satu koreksi nyata lebih dulu: tanpa ini, panel "Jejak audit" berbunyi
            # "belum ada koreksi" — gambar yang benar tetapi tidak membuktikan apa pun
            # tentang human-in-the-loop, padahal itu inti BAB 4 dan 5.
            try:
                page.goto(f"{base}/po/{po_id}/review", wait_until="networkidle")
                # Nilainya **harus berbeda** dari hasil ekstraksi: formulir hanya mencatat
                # field yang berubah ("Hanya field yang berubah yang dicatat"). Percobaan
                # pertama mengisi nilai yang sama, sehingga tidak ada entri audit dan
                # panel jejak tetap kosong — padahal skrip sudah mengaku "koreksi disimpan".
                page.fill("input[name=payment_terms]", "30% DP, 70% setelah barang diterima")
                page.click('form[action="/po/%d/review"] button[type=submit]' % po_id)
                page.wait_for_load_state("networkidle")

                # Verifikasi, bukan asumsi: baca halaman detail dan pastikan jejak audit
                # tidak lagi berbunyi "belum ada koreksi".
                halaman_detail = page.request.get(f"{base}/po/{po_id}")
                isi = halaman_detail.text()
                if "Belum ada koreksi" in isi:
                    catatan.append("⚠ koreksi tidak tercatat (nilai mungkin sama)")
                    anotasi("koreksi tidak tercatat", "halaman detail masih tanpa entri audit", "warning")
                else:
                    catatan.append("• 1 koreksi tersimpan dan tercatat di jejak audit")
            except Exception as e:  # noqa: BLE001
                catatan.append(f"⚠ koreksi contoh gagal: {e}")

            foto(GAMBAR["review"], f"/po/{po_id}/review", "review: nilai mesin vs final")
            foto(GAMBAR["audit"], f"/po/{po_id}", "detail: jejak audit")
            if page_ponsel is not None:
                foto(
                    PONSEL["review_ponsel"][0],
                    f"/po/{po_id}/review",
                    "review @390px (formulir item)",
                    halaman=page_ponsel,
                    ukur=True,
                )

            # Pemeriksaan isi, bukan hanya status HTTP: gambar yang "berhasil" tetapi
            # memuat "Pemasok: belum dikenali" pernah lolos ke repo dan membuat BAB 4
            # salah. Halaman detail adalah tempat klaim itu terbaca.
            # "belum dikenali" hanya muncul bila dokumen tidak memuat nama vendor sama
            # sekali. Bila namanya ada tetapi belum cocok ke master data, halaman
            # menampilkan nama itu (lihat `po_detail::nama_terbaca`).
            if "belum dikenali" in page.content():
                anotasi(
                    "pemasok tidak terbaca",
                    "halaman detail menampilkan 'Pemasok: belum dikenali' — nama vendor tidak "
                    "terbaca dari dokumen, sehingga g4-7 tidak menunjukkan penautan pemasok",
                    "warning",
                )
                catatan.append("⚠ pemasok tidak terbaca dari dokumen")
            else:
                catatan.append("• nama pemasok tampil di halaman detail")
        else:
            catatan.append(
                "✘ tidak ada PO di database: jalankan migrasi + seed sebelum mengambil gambar"
            )

        if page_ponsel is not None:
            page_ponsel.context.close()
        browser.close()

    print("\n".join(catatan))
    print(f"\n{berhasil} berkas tersimpan di {keluar}")
    anotasi("hasil tangkapan layar", " | ".join(catatan))
    return berhasil


# ---------------------------------------------------------------------------
# Uji mandiri
# ---------------------------------------------------------------------------


def _self_test() -> int:
    """Periksa bagian yang tidak butuh peramban: parser id PO & daftar halaman."""
    gagal = 0

    def cek(nama: str, syarat: bool, detail: str = "") -> None:
        nonlocal gagal
        if syarat:
            print(f"  ✔ {nama}")
        else:
            gagal += 1
            print(f"  ✘ {nama}{(' — ' + detail) if detail else ''}")

    cek("id PO terbaca dari tautan review", cari_po_id('<a href="/po/42/review">Tinjau</a>') == 42)
    cek("tanpa tautan → None", cari_po_id("<p>tidak ada PO</p>") is None)
    cek(
        "id pertama dipakai bila ada beberapa",
        cari_po_id('/po/7/review /po/9/review') == 7,
    )
    cek("lima berkas gambar terdaftar", len(GAMBAR) == 5)
    cek(
        "semua id PO terambil berurutan tanpa duplikat",
        cari_semua_po_id('/po/9/review<a href="/po/4/review">/po/9/review') == [9, 4],
    )
    cek("viewport desktop", VIEWPORT["width"] >= 1024)
    cek("viewport ponsel di bawah breakpoint 820", VIEWPORT_PONSEL["width"] < 820)
    cek("dua halaman difoto di ponsel", len(PONSEL) == 2)

    # `cek_lebar` diuji dengan jawaban JS buatan — tanpa peramban.
    def ukur(scroll: int, client: int, tbl: int = 0) -> dict:
        return {"scroll": scroll, "client": client, "tbl": tbl}

    lebar = cek_lebar(lambda _js: ukur(390, 390, 700))
    cek("halaman pas: tidak melebar walau tabel 700px", not lebar["melebar"])
    cek("lebar tabel tetap dilaporkan", lebar["tbl"] == 700)
    cek(
        "halaman 1200px pada viewport 390px dianggap melebar",
        cek_lebar(lambda _js: ukur(1200, 390))["melebar"],
    )
    # Perbandingannya sengaja tanpa kelonggaran: 1px pun berarti ada yang tidak muat.
    # Kalau kelak kelonggaran ditambahkan, uji ini gagal dan memaksa keputusan itu ditulis
    # sadar — bukan tersembunyi di dalam fungsi.
    cek("kelebihan 1px tetap dihitung melebar", cek_lebar(lambda _js: ukur(391, 390))["melebar"])

    # JS yang dikirim harus menyebut elemen yang benar — salah nama kelas membuat
    # pengukuran selalu 0 dan pemeriksaan responsif diam-diam tidak memeriksa apa pun.
    dikirim: list[str] = []
    cek_lebar(lambda js: (dikirim.append(js), ukur(390, 390))[1])
    cek("query memakai kelas .tbl", ".tbl" in dikirim[0])
    cek("mengukur scrollWidth dokumen", "scrollWidth" in dikirim[0])

    print()
    if gagal == 0:
        print("✔ self-test lulus (tangkapan layar)")
        return 0
    print(f"✘ {gagal} pemeriksaan gagal")
    return 1


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Ambil tangkapan layar untuk lampiran skripsi")
    ap.add_argument("--keluar", default="docs/bab5/gambar", help="folder keluaran PNG")
    ap.add_argument("--base", default=None, help="URL server yang sudah berjalan (opsional)")
    ap.add_argument("--self-test", action="store_true", help="uji bagian non-peramban")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()

    keluar = Path(args.keluar)
    if not keluar.is_absolute():
        keluar = ROOT / keluar

    base = args.base or f"http://127.0.0.1:{os.environ.get('PORT_SHOT', '3211')}"
    base = base.rstrip("/")

    proses = None
    try:
        if not args.base:
            # Bangun bila perlu, lalu nyalakan server dengan data contoh.
            app = ROOT / "target" / "debug" / "po-app"
            if not app.exists():
                print("… membangun biner po-app")
                hasil = jalankan(["cargo", "build", "-p", "po-app", "--bin", "po-app"])
                if hasil.returncode != 0:
                    print(hasil.stderr[-3000:], file=sys.stderr)
                    return 1

            bind = os.environ.get("BIND_ADDR", "127.0.0.1:3211")
            env = {"BIND_ADDR": bind}
            db_url = os.environ.get("DATABASE_URL")

            # Siapkan database: migrasi + data contoh + satu akun nyata, supaya halaman
            # dasbor tidak kosong dan login bisa dilakukan.
            #
            # `seed-synthetic` sengaja dilewati: seed itu membuat 54 PO berstatus campuran
            # tanpa berkas sumber, sehingga halaman review akan menampilkan "belum ada
            # berkas". Untuk gambar skripsi, lebih jujur satu PO yang benar-benar melewati
            # pipeline (unggah → ekstraksi) daripada 54 baris tanpa asal-usul.
            if db_url:
                for langkah in (["migrate"], ["seed"]):
                    r = jalankan([str(app), *langkah], env)
                    if r.returncode != 0:
                        print(f"⚠ {' '.join(langkah)} gagal: {r.stderr[-500:]}")

                sandi = os.environ.get("PO_PASSWORD", "")
                if sandi:
                    jalankan(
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

        if not tunggu_server(base):
            print(f"✘ server tidak menjawab di {base}", file=sys.stderr)
            return 1

        app = ROOT / "target" / "debug" / "po-app"
        return 0 if ambil(base, keluar, app) > 0 else 1
    finally:
        if proses is not None:
            proses.terminate()
            try:
                proses.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proses.kill()


if __name__ == "__main__":
    sys.exit(main())
