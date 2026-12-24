#!/usr/bin/env python3
"""Pemeriksa statis berkas despliegue: `Dockerfile`, `.dockerignore`,
`docker-compose.yml`, `deploy/Caddyfile`, dan skrip cadangan `deploy/*.sh`.

Mengapa perlu: berkas-berkas itu tidak dikompilasi dan tidak punya uji unit, tetapi
kesalahannya baru muncul di VPS — saat tidak ada yang bisa melihatnya. Yang paling
mahal justru kesalahan yang **diam-diam**: `COPY` ke jalur yang tidak ada, aset CSS
yang tidak ikut ke image (halaman tampil tanpa gaya, health check tetap hijau), port
yang terbuka ke seluruh internet, atau kunci API yang tertanam di layer image.

Pemeriksa ini berjalan tanpa Docker (`make verify-all`), jadi ia hanya memeriksa hal
yang memang dapat diketahui dari teks berkas. Yang memerlukan Docker — image benar-benar
bisa dibuild dan berjalan — diuji oleh workflow `docker-image`.

Pemakaian:
    python3 tools/ci/cek_docker.py                 # periksa repo ini
    python3 tools/ci/cek_docker.py --self-test     # uji pemeriksa itu sendiri
"""

from __future__ import annotations

import argparse
import fnmatch
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path

# Kunci yang dibaca kode tetapi sengaja tidak ada di compose/.env.example.
# Nilai: alasan. Daftar ini harus tetap pendek — setiap tambahan adalah utang dokumentasi.
OPSIONAL = {
    "MOCK_OCR_TEXT": "khusus uji/eksperimen; mesin mock tidak dipakai di produksi",
    "MOCK_OCR_CONFIDENCE": "khusus uji/eksperimen; mesin mock tidak dipakai di produksi",
    "SEED_FILE": "perintah seed tidak dijalankan di server publik (akun contoh)",
    "SYNTHETIC_SEED_FILE": "dataset sintetis untuk evaluasi, bukan kebutuhan runtime",
}

# Kunci yang dibaca alat build/sistem, bukan konfigurasi aplikasi.
SISTEM = {"CARGO_MANIFEST_DIR", "PATH", "PATHEXT"}

# Kunci yang tidak muncul sebagai `env::var` di kode kita karena dibaca pustaka.
LEWAT_PUSTAKA = {
    "RUST_LOG": "dibaca tracing_subscriber::EnvFilter, bukan env::var di kode kita",
}


class Hasil:
    def __init__(self) -> None:
        self.galat: list[str] = []
        self.lulus: list[str] = []

    def cek(self, kode: str, ok: bool, pesan: str) -> bool:
        if ok:
            self.lulus.append(f"{kode} {pesan}")
        else:
            self.galat.append(f"{kode} {pesan}")
        return ok


# --------------------------------------------------------------------- Dockerfile
def _baris_logis(teks: str) -> list[str]:
    """Gabungkan baris yang diakhiri `\\` (continuation) menjadi satu pernyataan."""
    out: list[str] = []
    buf = ""
    for baris in teks.splitlines():
        b = baris.strip()
        if b.startswith("#"):
            if not buf:
                continue
            continue
        if b.endswith("\\"):
            buf += b[:-1] + " "
            continue
        buf += b
        out.append(buf.strip())
        buf = ""
    if buf:
        out.append(buf.strip())
    return out


def _argumen(stmt: str) -> list[str]:
    """Pecah argumen sebuah pernyataan Dockerfile, hormati tanda kutip."""
    return [a.strip("\"'") for a in re.findall(r'"[^"]*"|\'[^\']*\'|\S+', stmt)[1:]]


def periksa_dockerfile(root: Path, h: Hasil) -> None:
    p = root / "Dockerfile"
    if not h.cek("D0", p.is_file(), "Dockerfile ada"):
        return
    stmt = _baris_logis(p.read_text(encoding="utf-8"))

    tahap: list[dict] = []
    for s in stmt:
        kata = s.split(None, 1)[0].upper() if s else ""
        if kata == "FROM":
            tahap.append({"dari": s, "stmt": []})
        elif tahap:
            tahap[-1]["stmt"].append(s)

    h.cek("D1", len(tahap) >= 2, f"multi-stage (ditemukan {len(tahap)} tahap)")
    if len(tahap) < 2:
        return
    builder, runtime = tahap[0], tahap[-1]
    h.cek("D2", re.search(r"\bAS\s+builder\b", builder["dari"], re.I) is not None, "tahap pertama diberi nama `builder`")

    semua = " ".join(builder["stmt"] + runtime["stmt"])
    h.cek("D3", "--locked" in " ".join(builder["stmt"]), "build memakai `--locked` (versi dependensi terkunci)")
    h.cek("D4", "--release" in " ".join(builder["stmt"]), "build memakai `--release`")

    # Sumber COPY harus benar-benar ada. Yang tidak ada membuat build gagal dengan pesan
    # yang jelas, tetapi lebih baik ketahuan di `make verify-all` daripada di VPS.
    salin: list[tuple[str, str]] = []  # (sumber, tujuan)
    for t in tahap:
        for s in t["stmt"]:
            if not s.upper().startswith("COPY "):
                continue
            args = [a for a in _argumen(s) if not a.startswith("--")]
            if any(a.startswith("--from=") for a in _argumen(s)):
                continue
            if len(args) < 2:
                continue
            for src in args[:-1]:
                salin.append((src, args[-1]))
    for src, _tujuan in salin:
        jalur = (root / src.lstrip("./")).resolve()
        h.cek("D5", jalur.exists(), f"sumber COPY `{src}` ada di repo")

    h.cek(
        "D6",
        not any(src in (".", "./", "*") for src, _ in salin),
        "tidak ada `COPY . .` (konteks build dibatasi ke berkas yang memang dibutuhkan)",
    )
    h.cek(
        "D7",
        not any(src.endswith("seed.sql") for src, _ in salin),
        "`db/seed.sql` (akun contoh) tidak ikut ke image",
    )

    rt = " ".join(runtime["stmt"])
    for paket in ("poppler-utils", "tesseract-ocr", "tesseract-ocr-ind"):
        h.cek("D8", re.search(rf"\b{re.escape(paket)}\b", rt) is not None, f"runtime memasang `{paket}`")
    h.cek("D9", "/healthz" in rt and "HEALTHCHECK" in rt, "HEALTHCHECK memeriksa `/healthz`")
    h.cek("D10", 'VOLUME ["/data"]' in rt.replace("'", '"'), "volume `/data` dideklarasikan")
    h.cek("D11", "EXPOSE 3000" in rt, "port 3000 diekspos")

    user = [s for s in runtime["stmt"] if s.upper().startswith("USER ")]
    h.cek(
        "D12",
        bool(user) and _argumen(user[-1])[0] not in ("root", "0", "0:0"),
        f"runtime berjalan sebagai user non-root ({_argumen(user[-1])[0] if user else 'tidak ada USER'})",
    )
    workdir = [s for s in runtime["stmt"] if s.upper().startswith("WORKDIR ")]
    h.cek("D13", bool(workdir), "runtime menetapkan WORKDIR (jalur aset relatif bergantung padanya)")

    # Rahasia tidak boleh tertanam di image: `ENV OPENAI_API_KEY=sk-...` akan terbakar
    # ke layer dan terbaca siapa pun yang bisa `docker inspect` atau menarik image.
    for t in tahap:
        for s in t["stmt"]:
            if not re.match(r"^(ENV|ARG)\b", s, re.I):
                continue
            for m in re.finditer(r"([A-Z_0-9]*(?:API_KEY|PASSWORD|SECRET|TOKEN)[A-Z_0-9]*)\s*=\s*(\S+)", s):
                nilai = m.group(2).strip("\"'")
                if nilai and not nilai.startswith("$"):
                    h.cek("D14", False, f"rahasia `{m.group(1)}` tidak boleh bernilai literal di Dockerfile")
    h.cek("D14", not any("D14" in g for g in h.galat), "tidak ada rahasia literal di ENV/ARG")

    # Tiga aset yang dibaca relatif terhadap direktori kerja harus ikut ke image.
    tujuan = [t.lstrip("./") for _s, t in salin if t.startswith("./") or not t.startswith("/")]
    for aset in ("prompts", "templates"):
        h.cek("D15", aset in tujuan, f"aset `{aset}/` disalin ke image")
    statis = [s for s, _t in salin if "static" in s]
    h.cek("D16", bool(statis), "aset statis disalin ke image")
    env_static = re.search(r"STATIC_DIR\s*=\s*(\S+)", rt)
    h.cek("D17", env_static is not None, "image menetapkan `STATIC_DIR`")
    if env_static and statis:
        # STATIC_DIR=/app/static harus cocok dengan tujuan COPY (WORKDIR /app + ./static).
        wd = _argumen(workdir[-1])[0].rstrip("/") if workdir else ""
        nilai = env_static.group(1).strip("\"'").rstrip("/")
        cocok = False
        for _s, t in salin:
            if "static" not in _s:
                continue
            t = t.lstrip("./")
            kandidat = f"{wd}/{t}".replace("//", "/")
            cocok = cocok or kandidat == nilai
        h.cek("D18", cocok, f"`STATIC_DIR={nilai}` menunjuk folder hasil COPY")

    h.cek("D19", "Cargo.lock" in " ".join(builder["stmt"]), "builder menyalin `Cargo.lock`")
    h.cek("D20", "seed" not in rt.lower() or "seed.sql" not in rt, "runtime tidak memasang data seed")


# ------------------------------------------------------------------- .dockerignore
def _pola_abaikan(pola: str) -> str:
    return pola.strip().rstrip("/")


def periksa_dockerignore(root: Path, h: Hasil, salin: list[tuple[str, str]] | None = None) -> None:
    p = root / ".dockerignore"
    if not h.cek("I0", p.is_file(), ".dockerignore ada"):
        return
    pola = [
        _pola_abaikan(b)
        for b in p.read_text(encoding="utf-8").splitlines()
        if b.strip() and not b.strip().startswith("#")
    ]
    positif = [x for x in pola if not x.startswith("!")]
    for wajib, alasan in (
        (".env", "rahasia"),
        (".git", "riwayat"),
        ("target", "artefak build"),
        ("data", "berkas unggahan & dataset"),
    ):
        h.cek("I1", wajib in positif, f"`.dockerignore` mengecualikan `{wajib}` ({alasan})")
    h.cek(
        "I2",
        not any(x in (".env", ".env.*") for x in pola if x.startswith("!")),
        "tidak ada pola yang menghidupkan kembali `.env`",
    )
    # Berkas yang disalin Dockerfile tidak boleh ikut diabaikan.
    for src, _tujuan in salin or []:
        nama = src.lstrip("./")
        diabaikan = any(
            fnmatch.fnmatch(nama, pola) or nama.startswith(_pola_abaikan(pola) + "/")
            for pola in positif
        )
        h.cek("I3", not diabaikan, f"`{nama}` (dibutuhkan build) tidak diabaikan oleh .dockerignore")


# ------------------------------------------------------------------- compose
def _blok_layanan(teks: str) -> dict[str, str]:
    """Kembalikan {nama_layanan: teks_blok} untuk bagian `services:`."""
    baris = teks.splitlines()
    mulai = next((i for i, b in enumerate(baris) if b.rstrip() == "services:"), None)
    if mulai is None:
        return {}
    hasil: dict[str, list[str]] = {}
    nama = None
    for b in baris[mulai + 1 :]:
        if b and not b.startswith(" "):
            break  # kunci tingkat atas berikutnya (mis. `volumes:`)
        m = re.match(r"^  ([A-Za-z0-9_.-]+):\s*$", b)
        if m:
            nama = m.group(1)
            hasil[nama] = []
        elif nama is not None:
            hasil[nama].append(b)
    return {k: "\n".join(v) for k, v in hasil.items()}


def _isi_daftar(blok: str, kunci: str) -> list[str]:
    """Ambil butir daftar (`- nilai`) di bawah `kunci:` pada satu blok YAML."""
    baris = blok.splitlines()
    for i, b in enumerate(baris):
        if re.match(rf"^\s*{re.escape(kunci)}:\s*$", b):
            indent = len(b) - len(b.lstrip())
            out: list[str] = []
            for x in baris[i + 1 :]:
                if not x.strip():
                    continue
                if len(x) - len(x.lstrip()) <= indent:
                    break
                m = re.match(r"^\s*-\s*(.+?)\s*$", x)
                if m:
                    out.append(m.group(1).strip("\"'"))
            return out
    return []


def _kunci_env(teks: str) -> set[str]:
    return set(re.findall(r"^\s{2,}([A-Z][A-Z_0-9]*):", teks, re.M))


def periksa_compose(root: Path, h: Hasil) -> set[str]:
    p = root / "docker-compose.yml"
    if not h.cek("C0", p.is_file(), "docker-compose.yml ada"):
        return set()
    teks = p.read_text(encoding="utf-8")
    layanan = _blok_layanan(teks)
    h.cek("C1", {"app", "worker"} <= set(layanan), f"layanan `app` dan `worker` ada ({sorted(layanan)})")
    if not {"app", "worker"} <= set(layanan):
        return set()

    # Jangkar YAML (`x-lingkungan: &lingkungan`) dipakai ulang oleh kedua layanan.
    jangkar = {}
    for m in re.finditer(r"^([A-Za-z0-9_.-]+):\s*&([A-Za-z0-9_.-]+)\s*$", teks, re.M):
        jangkar[m.group(2)] = m.group(1)

    def env_layanan(nama: str) -> str:
        blok = layanan[nama]
        m = re.search(r"^\s{4}environment:\s*(.*)$", blok, re.M)
        if not m:
            return ""
        sisa = m.group(1).strip()
        if sisa.startswith("*"):
            kunci = sisa[1:]
            # Ambil isi blok jangkar.
            for nama_blok, alias in jangkar.items():
                if nama_blok != kunci:
                    continue
                mm = re.search(
                    rf"^{re.escape(alias)}:\s*&{re.escape(kunci)}\s*$\n(.*?)(?=^\S|\Z)",
                    teks,
                    re.M | re.S,
                )
                return mm.group(1) if mm else ""
            return ""
        return blok[m.end() :]

    env_app = env_layanan("app")
    env_worker = env_layanan("worker")
    kunci_app = _kunci_env(env_app)
    kunci_worker = _kunci_env(env_worker)
    h.cek("C2", kunci_app == kunci_worker and bool(kunci_app), "app dan worker memakai environment yang sama")

    h.cek("C3", "- data:/data" in layanan["app"], "app memasang volume `data` ke `/data`")
    h.cek("C4", "- data:/data" in layanan["worker"], "worker memasang volume `data` yang sama")
    m = re.search(r"DATABASE_URL:\s*(\S+)", env_app)
    h.cek("C5", bool(m) and m.group(1).startswith("sqlite:///data/"), "DATABASE_URL menunjuk volume persisten")
    m = re.search(r"UPLOAD_DIR:\s*(\S+)", env_app)
    h.cek("C6", bool(m) and m.group(1).startswith("/data/"), "UPLOAD_DIR menunjuk volume persisten")

    # Port hanya boleh diikat ke loopback: 0.0.0.0 membuat sesi dapat disadap di jaringan.
    port = _isi_daftar(layanan["app"], "ports")
    h.cek("C7", bool(port), "app memetakan port")
    for pmap in port:
        # Bentuk `"3000:3000"` dan `0.0.0.0:3000:3000` sama-sama mengikat ke semua
        # antarmuka — persis yang tidak boleh terjadi tanpa TLS.
        h.cek(
            "C8",
            re.match(r"^(127\.0\.0\.1|\[::1\]):\d+:\d+$", pmap) is not None,
            f"port `{pmap}` hanya diikat ke loopback",
        )

    m = re.search(r"COOKIE_SECURE:\s*\$\{COOKIE_SECURE:-(\d)\}", env_app)
    h.cek("C9", bool(m) and m.group(1) == "1", "bawaan `COOKIE_SECURE` adalah 1 (aman)")
    h.cek("C10", "privileged: true" not in teks, "tidak ada `privileged: true`")
    h.cek("C11", "network_mode: host" not in teks, "tidak ada `network_mode: host`")
    h.cek("C12", not re.search(r"^\s*user:\s*root", teks, re.M), "tidak ada layanan yang berjalan sebagai root")

    for kunci in ("OPENAI_API_KEY", "GEMINI_API_KEY", "GROQ_API_KEY"):
        m = re.search(rf"{kunci}:\s*(\S+)", env_app)
        h.cek(
            "C13",
            bool(m) and m.group(1).startswith("${") and ":-}" in m.group(1),
            f"`{kunci}` diambil dari environment (bukan nilai literal)",
        )

    w = layanan["worker"]
    h.cek("C14", "extract-queue" in w, "worker menjalankan `extract-queue`")
    h.cek("C15", "while true" in w and "sleep" in w, "worker berulang (loop + jeda)")
    h.cek(
        "C16",
        re.search(r"depends_on:.*?app:.*?condition:\s*service_healthy", w, re.S) is not None,
        "worker menunggu app sehat sebelum ikut menjalankan migrasi",
    )
    h.cek("C17", re.search(r"healthcheck:\s*\n\s*disable:\s*true", w) is not None, "healthcheck worker dimatikan")
    # ENTRYPOINT image adalah `po-app`; `command` compose menjadi argumennya. Tanpa
    # `entrypoint`, worker menjalankan `po-app sh -c ...` dan langsung gagal.
    h.cek("C18", re.search(r"^\s*entrypoint:", w, re.M) is not None, "worker menimpa ENTRYPOINT image")

    # ------------------------------------------------- Redis (pembatas login)
    #
    # Tanpa Redis, batas "10 percobaan per akun / 15 menit" hanya berlaku per proses:
    # dua replika = dua kali jatah, dan restart menghapus hitungan. Empat pemeriksaan di
    # bawah menjaga agar layanan itu **tidak** menjadi celah baru: tidak menerbitkan port
    # (tanpa TLS + tanpa AUTH itu berarti terbuka ke internet), menyimpan datanya (kalau
    # tidak, penyerang cukup menunggu `restart`), dan dijangkau lewat nama layanan.
    ada_redis = "redis" in layanan
    h.cek("C19", ada_redis, f"layanan `redis` (pembatas login bersama) ada ({sorted(layanan)})")
    if ada_redis:
        r = layanan["redis"]
        h.cek("C20", not _isi_daftar(r, "ports"), "redis tidak menerbitkan port ke luar jaringan compose")
        h.cek(
            "C21",
            re.search(r"--appendonly\b[\s\S]{0,40}?\byes\b", r) is not None,
            "redis menyimpan hitungan (appendonly) agar restart tidak mengembalikan jatah",
        )
        h.cek("C22", re.search(r"^\s*healthcheck:", r, re.M) is not None, "redis punya healthcheck")
        m = re.search(r"REDIS_URL:\s*(\S+)", env_app)
        h.cek(
            "C23",
            bool(m) and "redis:6379" in (m.group(1) if m else ""),
            "REDIS_URL menunjuk layanan `redis` di jaringan compose",
        )
    return kunci_app


# ------------------------------------------------------------------- Caddyfile
def periksa_caddy(root: Path, h: Hasil) -> None:
    p = root / "deploy" / "Caddyfile"
    if not h.cek("P0", p.is_file(), "deploy/Caddyfile ada"):
        return
    teks = p.read_text(encoding="utf-8")
    h.cek("P1", "reverse_proxy 127.0.0.1:3000" in teks, "Caddy meneruskan ke 127.0.0.1:3000")
    # Header keamanan sudah dipasang aplikasi. Mendefinisikannya lagi di proxy membuat dua
    # sumber kebenaran yang bisa berbeda — persis jenis drift yang ditemukan di docs/14 §7.
    # Komentar tidak dihitung: yang diperiksa hanya direktif yang benar-benar dijalankan.
    direktif = "\n".join(b for b in teks.splitlines() if not b.lstrip().startswith("#"))
    for header in ("X-Frame-Options", "Content-Security-Policy", "X-Content-Type-Options"):
        h.cek("P2", header.lower() not in direktif.lower(), f"Caddy tidak mendefinisikan ulang `{header}`")
    h.cek("P3", "{$DOMAIN:" in teks, "domain dapat diganti lewat environment")
    # `/metrics` sengaja tanpa autentikasi di aplikasi (perayap tidak memegang sesi), jadi
    # pembatasannya wajib ada di proxy. Yang diperiksa: ada penyaring `/metrics`, ada daftar
    # jaringan internal, dan ada jawaban penolakan. Tanpa ketiganya, metrik operasional
    # terbuka ke publik — dan tidak ada kode aplikasi yang bisa menutupnya.
    h.cek(
        "P4",
        re.search(r"path\s+/metrics", direktif) is not None
        and "not remote_ip" in direktif
        and re.search(r"respond\s+@\S+.*\b403\b", direktif) is not None,
        "Caddy membatasi /metrics ke jaringan internal",
    )


# ------------------------------------------------------------------- environment
def kunci_dari_kode(root: Path) -> set[str]:
    kunci: set[str] = set()
    for pola in ("crates/**/*.rs", "eval/**/*.rs"):
        for f in root.glob(pola):
            t = f.read_text(encoding="utf-8", errors="replace")
            kunci |= set(re.findall(r'env::var\("([A-Z_0-9]+)"\)', t))
            kunci |= set(re.findall(r'env_or\("([A-Z_0-9]+)"', t))
    return kunci - SISTEM


def kunci_dari_env_example(root: Path) -> set[str]:
    p = root / ".env.example"
    if not p.is_file():
        return set()
    # Baris berkomentar ikut dihitung: di berkas contoh, komentar adalah dokumentasi.
    return set(re.findall(r"^#?\s*([A-Z][A-Z_0-9]*)\s*=", p.read_text(encoding="utf-8"), re.M))


def periksa_environment(root: Path, h: Hasil, kunci_compose: set[str]) -> None:
    kode = kunci_dari_kode(root)
    contoh = kunci_dari_env_example(root)
    if not h.cek("E0", bool(kode), "kunci environment berhasil dibaca dari kode"):
        return
    for k in sorted(kode - kunci_compose - contoh - set(OPSIONAL) - set(LEWAT_PUSTAKA)):
        h.cek("E1", False, f"kunci `{k}` dibaca kode tetapi tidak ada di compose maupun .env.example")
    h.cek("E1", not any(g.startswith("E1 ") for g in h.galat), "setiap kunci env yang dibaca kode terdokumentasi")
    for k in sorted(contoh - kode - set(LEWAT_PUSTAKA)):
        h.cek("E2", False, f"kunci `{k}` ada di .env.example tetapi tidak dibaca kode (dokumen basi)")
    h.cek("E2", not any(g.startswith("E2 ") for g in h.galat), ".env.example tidak memuat kunci basi")
    for k in sorted(set(OPSIONAL) - kode):
        h.cek("E3", False, f"kunci `{k}` ada di daftar OPSIONAL tetapi tidak lagi dibaca kode")
    h.cek("E3", not any(g.startswith("E3 ") for g in h.galat), "daftar OPSIONAL tetap relevan")


# ------------------------------------------------------------------- orchestration
def salin_dockerfile(root: Path) -> list[tuple[str, str]]:
    p = root / "Dockerfile"
    if not p.is_file():
        return []
    out: list[tuple[str, str]] = []
    for s in _baris_logis(p.read_text(encoding="utf-8")):
        if not s.upper().startswith("COPY "):
            continue
        args = _argumen(s)
        if any(a.startswith("--from=") for a in args):
            continue
        args = [a for a in args if not a.startswith("--")]
        if len(args) >= 2:
            out += [(src, args[-1]) for src in args[:-1]]
    return out


def _tanpa_komentar(teks: str) -> str:
    """Baris komentar dibuang sebelum pemeriksaan isi skrip.

    Tanpa ini, pemeriksa akan menuduh `deploy/backup.sh` karena **komentarnya** menyebut
    `cp /data/app.db` sebagai contoh yang salah — memeriksa dokumentasi, bukan perilaku.
    """
    return "\n".join(b for b in teks.splitlines() if not b.lstrip().startswith("#"))


# --------------------------------------------------------- skrip cadangan
def periksa_cadangan(root: Path, h: Hasil) -> None:
    """`deploy/backup.sh` dan `deploy/restore.sh` tidak dikompilasi dan tidak punya uji
    unit, padahal kesalahannya baru terlihat saat cadangan justru dibutuhkan.

    Yang diperiksa hanya hal yang membuat cadangan bisa dipercaya, bukan gaya penulisan:
    penulis berhenti dulu (WAL ter-checkpoint), yang disalin seluruh volume (bukan
    `app.db` saja), arsip diverifikasi bisa dibaca, layanan hidup lagi lewat trap, dan
    pemulihan menolak menimpa data tanpa izin eksplisit.
    """
    cadangan = root / "deploy" / "backup.sh"
    restore = root / "deploy" / "restore.sh"
    if not h.cek("S1", cadangan.is_file() and restore.is_file(), "deploy/backup.sh & restore.sh ada"):
        return
    # Komentar tidak dihitung: skrip ini menjelaskan "kenapa bukan `cp /data/app.db`" di
    # kepalanya, dan penjelasan itu justru hal yang membuatnya dapat dipercaya.
    b = _tanpa_komentar(cadangan.read_text(encoding="utf-8"))
    r = _tanpa_komentar(restore.read_text(encoding="utf-8"))
    h.cek("S2", os.access(cadangan, os.X_OK), "backup.sh dapat dieksekusi")
    h.cek("S3", "docker compose stop" in b, "backup menghentikan penulis dulu (WAL ter-checkpoint)")
    h.cek("S4", "tar czf" in b and "cp /data/app.db" not in b, "backup menyalin seluruh volume, bukan app.db saja")
    h.cek("S5", "tar tzf" in b, "isi arsip cadangan diverifikasi terbaca")
    h.cek("S6", re.search(r"trap\s+\w+\s+EXIT", b) is not None, "layanan dihidupkan lagi lewat trap")
    h.cek("S7", "--paksa" in r and "tidak kosong" in r, "restore menolak menimpa volume berisi tanpa --paksa")
    h.cek("S8", "app.db" in r, "restore memastikan app.db ada setelah pemulihan")

    docs = root / "docs" / "14-deploy.md"
    teks = docs.read_text(encoding="utf-8") if docs.is_file() else ""
    h.cek("S9", "deploy/backup.sh" in teks and "deploy/restore.sh" in teks,
          "docs/14 menunjuk kedua skrip (dokumentasi tidak bercerita lain)")


def periksa(root: Path) -> Hasil:
    h = Hasil()
    periksa_dockerfile(root, h)
    periksa_dockerignore(root, h, salin_dockerfile(root))
    kunci = periksa_compose(root, h)
    periksa_caddy(root, h)
    periksa_cadangan(root, h)
    periksa_environment(root, h, kunci)
    return h


# ------------------------------------------------------------------- self-test
DOCKERFILE_BAik = """\
FROM rust:slim-bookworm AS builder
ARG WITH_TESSERACT=1
RUN apt-get update && apt-get install -y pkg-config
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY eval ./eval
COPY migrations ./migrations
COPY db/schema.sql ./db/schema.sql
RUN cargo build --release --locked -p po-app --bin po-app

FROM debian:bookworm-slim AS runtime
RUN apt-get install -y poppler-utils tesseract-ocr tesseract-ocr-ind curl
WORKDIR /app
COPY --from=builder /src/target/release/po-app /usr/local/bin/po-app
COPY prompts ./prompts
COPY templates ./templates
COPY crates/po-app/static ./static
ENV STATIC_DIR=/app/static
USER poapp
VOLUME ["/data"]
EXPOSE 3000
HEALTHCHECK CMD curl -fsS http://127.0.0.1:3000/healthz || exit 1
ENTRYPOINT ["po-app"]
CMD ["serve"]
"""

COMPOSE_BAIK = """\
name: po-extract
x-lingkungan: &lingkungan
  DATABASE_URL: sqlite:///data/app.db
  UPLOAD_DIR: /data/uploads
  BIND_ADDR: 0.0.0.0:3000
  STATIC_DIR: /app/static
  OCR_ENGINE: ${OCR_ENGINE:-tesseract}
  TESSDATA_PREFIX: /opt/tessdata
  LLM_PROVIDER: ${LLM_PROVIDER:-mock}
  LLM_MODEL: ${LLM_MODEL:-gpt-4o-mini}
  OPENAI_API_KEY: ${OPENAI_API_KEY:-}
  GEMINI_API_KEY: ${GEMINI_API_KEY:-}
  GROQ_API_KEY: ${GROQ_API_KEY:-}
  COOKIE_SECURE: ${COOKIE_SECURE:-1}
  REDIS_URL: ${REDIS_URL:-redis://redis:6379}
  RUST_LOG: ${RUST_LOG:-info}

services:
  app:
    build:
      context: .
    image: po-extract:latest
    environment: *lingkungan
    volumes:
      - data:/data
    ports:
      - "127.0.0.1:3000:3000"

  worker:
    image: po-extract:latest
    depends_on:
      app:
        condition: service_healthy
    environment: *lingkungan
    volumes:
      - data:/data
    entrypoint: ["sh", "-c"]
    command: ["while true; do po-app extract-queue; sleep 60; done"]
    healthcheck:
      disable: true

  redis:
    image: redis:7-alpine
    command: ["redis-server", "--appendonly", "yes"]
    volumes:
      - redis:/data
    healthcheck:
      test: ["CMD", "redis-cli", "ping"]

volumes:
  data:
  redis:
"""

IGNORE_BAIK = """\
.env
.env.*
!.env.example
.git
target
data
db/*.db
db/seed.sql
docs
tools
"""

CADDY_BAIK = """\
{$DOMAIN:po.example.ac.id} {
\tencode zstd gzip
\t@metrik_luar {
\t\tpath /metrics
\t\tnot remote_ip 127.0.0.1/32 ::1/128 10.0.0.0/8
\t}
\trespond @metrik_luar "403 Forbidden" 403
\treverse_proxy 127.0.0.1:3000
}
"""

ENV_BAIK = """\
DATABASE_URL=sqlite://db/app.db
UPLOAD_DIR=./data/uploads
TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata
TESSERACT_LANG=ind+eng
TESSERACT_PSM=6
LLM_PROVIDER=mock
LLM_MODEL=gpt-4o-mini
OPENAI_API_KEY=
GEMINI_API_KEY=
GROQ_API_KEY=
BIND_ADDR=0.0.0.0:3000
COOKIE_SECURE=
OCR_ENGINE=mock
RUST_LOG=info
# PO_PASSWORD=
"""

KODE_BAIK = """\
fn main() {
    let _ = std::env::var("DATABASE_URL");
    let _ = std::env::var("UPLOAD_DIR");
    let _ = std::env::var("BIND_ADDR");
    let _ = std::env::var("COOKIE_SECURE");
    let _ = std::env::var("OCR_ENGINE");
    let _ = std::env::var("TESSDATA_PREFIX");
    let _ = std::env::var("TESSERACT_LANG");
    let _ = std::env::var("TESSERACT_PSM");
    let _ = std::env::var("LLM_PROVIDER");
    let _ = std::env::var("LLM_MODEL");
    let _ = std::env::var("OPENAI_API_KEY");
    let _ = std::env::var("GEMINI_API_KEY");
    let _ = std::env::var("GROQ_API_KEY");
    let _ = std::env::var("RUST_LOG");
    let _ = std::env::var("PO_PASSWORD");
    let _ = std::env::var("SEED_FILE");
    let _ = std::env::var("SYNTHETIC_SEED_FILE");
    let _ = std::env::var("MOCK_OCR_TEXT");
    let _ = std::env::var("MOCK_OCR_CONFIDENCE");
    let _ = std::env::var("CARGO_MANIFEST_DIR");
}
"""


CADANGAN_BAIK = """\
#!/bin/sh
set -eu
docker compose stop app worker
docker run --rm -v data:/data:ro alpine tar czf /backup/a.tar.gz -C /data .
docker run --rm -v b:/backup:ro alpine tar tzf /backup/a.tar.gz
pulihkan() { docker compose start app worker; }
trap pulihkan EXIT
"""

PULIHKAN_BAIK = """\
#!/bin/sh
set -eu
echo "volume tidak kosong; pakai --paksa bila memang itu yang diinginkan" >&2
docker run --rm -v data:/data alpine test -f /data/app.db
"""

DOCS14_BAIK = """\
# 14 — Deploy
Cadangan: `sh deploy/backup.sh`. Pemulihan: `sh deploy/restore.sh`.
"""


def _repo_palsu(tmp: Path) -> None:
    (tmp / "crates" / "po-app" / "src").mkdir(parents=True)
    (tmp / "crates" / "po-app" / "static").mkdir(parents=True)
    for d in ("eval", "migrations", "prompts", "templates", "db", "deploy", "docs"):
        (tmp / d).mkdir()
    (tmp / "crates" / "po-app" / "src" / "main.rs").write_text(KODE_BAIK)
    (tmp / "crates" / "po-app" / "static" / "app.css").write_text("body{}")
    (tmp / "prompts" / "extract_v1.md").write_text("p")
    (tmp / "templates" / "blank.pdf").write_bytes(b"%PDF-1.4\n")
    (tmp / "db" / "schema.sql").write_text("CREATE TABLE a (id INTEGER);")
    (tmp / "db" / "seed.sql").write_text("-- akun contoh\n")
    (tmp / "Cargo.toml").write_text("[workspace]\n")
    (tmp / "Cargo.lock").write_text("# lock\n")
    (tmp / "Dockerfile").write_text(DOCKERFILE_BAik)
    (tmp / "docker-compose.yml").write_text(COMPOSE_BAIK)
    (tmp / ".dockerignore").write_text(IGNORE_BAIK)
    (tmp / "deploy" / "Caddyfile").write_text(CADDY_BAIK)
    (tmp / "deploy" / "backup.sh").write_text(CADANGAN_BAIK)
    (tmp / "deploy" / "backup.sh").chmod(0o755)
    (tmp / "deploy" / "restore.sh").write_text(PULIHKAN_BAIK)
    (tmp / "docs" / "14-deploy.md").write_text(DOCS14_BAIK)
    (tmp / ".env.example").write_text(ENV_BAIK)


def uji_sendiri() -> int:
    """Bangun repo palsu yang diketahui benar, lalu rusak satu hal setiap kali dan
    pastikan pemeriksa menangkapnya. Pemeriksa yang tidak bisa gagal sama saja dengan
    tidak ada pemeriksa."""
    mutasi: list[tuple[str, str, callable]] = [
        ("D3", "hapus --locked", lambda t: t.write_text(t.read_text().replace("--locked ", ""))),
        ("D5", "COPY sumber tidak ada", lambda t: t.write_text(t.read_text().replace("COPY prompts ./prompts", "COPY prompt ./prompts"))),
        ("D7", "seed.sql ikut ke image", lambda t: t.write_text(t.read_text().replace("COPY templates ./templates", "COPY templates ./templates\nCOPY db/seed.sql ./db/seed.sql"))),
        ("D8", "tanpa tesseract-ocr-ind", lambda t: t.write_text(t.read_text().replace(" tesseract-ocr-ind", ""))),
        ("D12", "runtime sebagai root", lambda t: t.write_text(t.read_text().replace("USER poapp", "USER root"))),
        ("D14", "API key literal di ENV", lambda t: t.write_text(t.read_text().replace("ENV STATIC_DIR=/app/static", "ENV STATIC_DIR=/app/static OPENAI_API_KEY=sk-abc123"))),
        ("D18", "STATIC_DIR salah", lambda t: t.write_text(t.read_text().replace("STATIC_DIR=/app/static", "STATIC_DIR=/app/aset"))),
        ("I1", ".env tidak diabaikan", lambda t: t.write_text(t.read_text().replace(".env\n", "", 1))),
        ("I3", "aset yang dibutuhkan diabaikan", lambda t: t.write_text(t.read_text() + "crates\n")),
        ("C4", "worker tanpa volume", lambda t: t.write_text(t.read_text().replace("    volumes:\n      - data:/data\n    entrypoint:", "    entrypoint:"))),
        ("C8", "port terbuka ke 0.0.0.0", lambda t: t.write_text(t.read_text().replace('"127.0.0.1:3000:3000"', '"3000:3000"'))),
        ("C9", "COOKIE_SECURE bawaan 0", lambda t: t.write_text(t.read_text().replace("COOKIE_SECURE:-1", "COOKIE_SECURE:-0"))),
        ("C13", "API key literal di compose", lambda t: t.write_text(t.read_text().replace("${OPENAI_API_KEY:-}", "sk-abc123"))),
        ("C16", "worker tidak menunggu app", lambda t: t.write_text(t.read_text().replace("        condition: service_healthy\n", ""))),
        ("C18", "worker tanpa override ENTRYPOINT", lambda t: t.write_text(t.read_text().replace('    entrypoint: ["sh", "-c"]\n', ""))),
        ("P1", "Caddy ke alamat lain", lambda t: t.write_text(t.read_text().replace("127.0.0.1:3000", "127.0.0.1:8080"))),
        ("P2", "Caddy mendefinisikan ulang header", lambda t: t.write_text(t.read_text().replace("encode zstd gzip", "header X-Frame-Options DENY"))),
        ("C19", "tanpa layanan redis", lambda t: t.write_text(t.read_text().replace("  redis:\n    image: redis:7-alpine\n    command: [\"redis-server\", \"--appendonly\", \"yes\"]\n    volumes:\n      - redis:/data\n    healthcheck:\n      test: [\"CMD\", \"redis-cli\", \"ping\"]\n\n", ""))),
        ("C20", "redis membuka port ke host", lambda t: t.write_text(t.read_text().replace("    image: redis:7-alpine\n", "    image: redis:7-alpine\n    ports:\n      - \"6379:6379\"\n", 1))),
        ("C21", "redis tanpa penyimpanan", lambda t: t.write_text(t.read_text().replace("\"--appendonly\", \"yes\"", "\"--appendonly\", \"no\""))),
        ("P4", "Caddy membuka /metrics ke publik", lambda t: t.write_text(t.read_text().replace("\t\tnot remote_ip 127.0.0.1/32 ::1/128 10.0.0.0/8\n", ""))),
        ("S3", "backup tanpa menghentikan penulis", lambda t: t.write_text(t.read_text().replace("docker compose stop app worker\n", ""))),
        ("S4", "backup menyalin app.db saja", lambda t: t.write_text(t.read_text().replace("tar czf /backup", "cp /data/app.db /backup"))),
        ("S5", "arsip tidak diverifikasi", lambda t: t.write_text(t.read_text().replace("tar tzf /backup/a.tar.gz", "true"))),
        ("S7", "restore menimpa tanpa --paksa", lambda t: t.write_text(t.read_text().replace("pakai --paksa", "pakai apa saja"))),
        ("S9", "docs/14 tidak menunjuk skrip", lambda t: t.write_text(t.read_text().replace("sh deploy/restore.sh", "restore manual"))),
        ("E1", "kunci env baru tak terdokumentasi", lambda t: t.write_text(t.read_text().replace('env::var("RUST_LOG")', 'env::var("RUST_LOG");\n    let _ = std::env::var("FITUR_BARU")'))),
        ("E2", "kunci basi di .env.example", lambda t: t.write_text(t.read_text() + "KUNCI_BASI=1\n")),
    ]
    gagal = 0
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        _repo_palsu(tmp)
        h = periksa(tmp)
        if h.galat:
            print("✘ repo palsu yang seharusnya benar justru gagal:")
            for g in h.galat:
                print("   ", g)
            return 1
        print(f"✔ repo palsu yang benar lulus ({len(h.lulus)} pemeriksaan)")

        for kode, nama, ubah in mutasi:
            with tempfile.TemporaryDirectory() as d2:
                t2 = Path(d2)
                _repo_palsu(t2)
                berkas = {
                    "I": t2 / ".dockerignore",
                    "C": t2 / "docker-compose.yml",
                    "P": t2 / "deploy" / "Caddyfile",
                    "E": t2 / ".env.example",
                }
                target = berkas.get(kode[0], t2 / "Dockerfile")
                if kode == "E1":
                    target = t2 / "crates" / "po-app" / "src" / "main.rs"
                if kode.startswith("S"):
                    target = t2 / "deploy" / ("restore.sh" if kode in ("S7", "S8") else "backup.sh")
                if kode == "S9":
                    target = t2 / "docs" / "14-deploy.md"
                ubah(target)
                hh = periksa(t2)
                ketemu = any(g.startswith(kode + " ") for g in hh.galat)
                if ketemu:
                    print(f"✔ {kode} terdeteksi — {nama}")
                else:
                    gagal += 1
                    print(f"✘ {kode} TIDAK terdeteksi — {nama}")
    if gagal:
        print(f"\n✘ {gagal} mutasi tidak terdeteksi")
        return 1
    print(f"\n✔ self-test lulus ({len(mutasi)} mutasi terdeteksi)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", default=".", help="akar repo (default: direktori kerja)")
    ap.add_argument("--self-test", action="store_true", help="uji pemeriksa dengan repo palsu")
    args = ap.parse_args()

    if args.self_test:
        return uji_sendiri()

    root = Path(args.root).resolve()
    h = periksa(root)
    for l in h.lulus:
        print(f"  ✔ {l}")
    if h.galat:
        print("\n✘ pemeriksaan gagal:")
        for g in h.galat:
            print(f"  ✘ {g}")
        return 1
    print(f"\n✔ berkas despliegue konsisten ({len(h.lulus)} pemeriksaan)")
    return 0


if __name__ == "__main__":
    if shutil.which("python3") is None:  # pragma: no cover
        sys.exit(2)
    sys.exit(main())
