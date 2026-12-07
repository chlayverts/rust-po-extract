#!/usr/bin/env python3
"""Mirror Python untuk memeriksa logika lapisan web tanpa toolchain Rust.

Sandbox pengembangan tidak memiliki `cargo`, sehingga modul web tidak dapat dikompilasi
di sini. Skrip ini **bukan** pengganti `cargo test`; ia hanya memeriksa bagian yang
murni logika dan mudah salah:

1. escape HTML (semua jalur harus lolos),
2. ambang badge keyakinan (hijau/kuning/merah),
3. cookie parsing & atribut keamanan,
4. `is_safe_next` (anti open redirect),
5. sanitasi nama berkas unggahan (anti path traversal),
6. parsing filter & paginasi daftar PO (termasuk filter prioritas),
7. build_patch: hanya perubahan nyata yang masuk patch (termasuk prioritas),
8. hash token sesi (SHA-256) terhadap vektor uji.

Jalankan:  python3 tools/web/preview_web.py
"""

from __future__ import annotations

import hashlib
import sys
from dataclasses import dataclass, field


FAILED: list[str] = []


def check(name: str, got, want) -> None:
    if got != want:
        FAILED.append(f"{name}: dapat {got!r}, harusnya {want!r}")


# ---------------------------------------------------------------------------
# 1. escape HTML
# ---------------------------------------------------------------------------
def esc(s: str) -> str:
    table = {
        "&": "&amp;",
        "<": "&lt;",
        ">": "&gt;",
        '"': "&quot;",
        "'": "&#39;",
    }
    return "".join(table.get(c, c) for c in s)


check("esc tag", esc("<script>"), "&lt;script&gt;")
check("esc amp", esc("a & b"), "a &amp; b")
check("esc kutip", esc('"x"'), "&quot;x&quot;")
check("esc aman", esc("PT Maju Jaya 2026"), "PT Maju Jaya 2026")
assert "<" not in esc("<img src=x onerror=alert(1)>"), "escape bocor"

# ---------------------------------------------------------------------------
# 2. badge keyakinan
# ---------------------------------------------------------------------------
def badge(score: float) -> str:
    s = max(0.0, min(1.0, score))
    if s >= 0.95:
        return f"badge ok|{s:.2f}"
    if s >= 0.80:
        return f"badge warn|{s:.2f}"
    return f"badge bad|{s:.2f}"


check("badge 1.00", badge(1.0), "badge ok|1.00")
check("badge 0.95", badge(0.95), "badge ok|0.95")
check("badge 0.94", badge(0.94), "badge warn|0.94")
check("badge 0.80", badge(0.80), "badge warn|0.80")
check("badge 0.79", badge(0.79), "badge bad|0.79")
check("badge di atas 1", badge(1.7), "badge ok|1.00")
check("badge negatif", badge(-2.0), "badge bad|0.00")

# ---------------------------------------------------------------------------
# 3. cookie sesi
# ---------------------------------------------------------------------------
def cookie_value(header: str | None, name: str) -> str | None:
    if not header:
        return None
    for part in header.split(";"):
        part = part.strip()
        if "=" in part:
            k, v = part.split("=", 1)
            if k.strip() == name:
                return v.strip()
    return None


check("cookie tengah", cookie_value("a=1; po_session=abc; b=2", "po_session"), "abc")
check("cookie absen", cookie_value("a=1; b=2", "po_session"), None)
check("cookie header kosong", cookie_value("", "po_session"), None)
check("cookie nama mirip", cookie_value("po_session_lama=x", "po_session"), None)
check("cookie spasi", cookie_value("  po_session = nilai  ", "po_session"), "nilai")

cookie = "po_session=tok; Path=/; HttpOnly; SameSite=Lax; Max-Age=3600"
for attr in ("HttpOnly", "SameSite=Lax", "Max-Age=3600", "Path=/"):
    assert attr in cookie, f"cookie harus memuat {attr}"

# ---------------------------------------------------------------------------
# 4. anti open redirect
# ---------------------------------------------------------------------------
def is_safe_next(n: str) -> bool:
    n = n.strip()
    return (
        n.startswith("/")
        and not n.startswith("//")
        and "\\" not in n
        and "\n" not in n
        and "\r" not in n
        and len(n) <= 200
    )


for good in ["/", "/po", "/po/12/review"]:
    check(f"next aman {good}", is_safe_next(good), True)
for bad in [
    "//situs-jahat.example",
    "https://situs-jahat.example",
    "javascript:alert(1)",
    "/\\jahat",
    "/ok\nLocation: http://jahat",
    "",
    "/" + "a" * 300,
]:
    check(f"next ditolak {bad[:20]!r}", is_safe_next(bad), False)

# ---------------------------------------------------------------------------
# 5. sanitasi nama berkas
# ---------------------------------------------------------------------------
def sanitize_file_name(raw: str, ext: str) -> str:
    # Buang komponen jalur (kedua jenis pemisah), lalu ambil bagian sebelum titik terakhir.
    last = raw.replace("\\", "/").rsplit("/", 1)[-1]
    base = last.rsplit(".", 1)[0] if "." in last else last
    ok = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 -_()")
    cleaned = "".join(c if c in ok else "_" for c in base)[:80].strip()
    return f"{cleaned or 'dokumen'}.{ext}"


check("nama aman", sanitize_file_name("PO Vendor A.pdf", "pdf"), "PO Vendor A.pdf")
check("traversal", sanitize_file_name("../../etc/passwd", "png"), "passwd.png")
check("jalur windows", sanitize_file_name("C:\\Windows\\system32\\x.pdf", "pdf"), "x.pdf")
traversal = sanitize_file_name("C:\\Windows\\system32\\x.pdf", "pdf")
for ch in "/\\:":
    assert ch not in traversal, f"nama berkas masih memuat {ch}"
check("kosong", sanitize_file_name(".pdf", "pdf"), "dokumen.pdf")
assert len(sanitize_file_name("a" * 300, "pdf")) <= 85

# ---------------------------------------------------------------------------
# 6. filter daftar PO
# ---------------------------------------------------------------------------
STATUSES = ("draft", "extracted", "needs_review", "auto_accepted", "approved", "rejected")
PER_PAGE = 20


def parse_filter(params: dict[str, str]) -> dict:
    page = int(params.get("page", "1") or 1) if params.get("page", "").isdigit() else 1
    page = max(1, page)
    status = params.get("status", "").strip()
    status = status if status in STATUSES else None
    q = params.get("q", "").strip() or None
    if q and len(q) > 100:
        q = None
    offset = (page - 1) * PER_PAGE
    # Prioritas: hanya dua nilai sah; selain itu diabaikan (bukan diteruskan ke SQL).
    priority = params.get("priority", "").strip().lower()
    priority = priority if priority in ("urgent", "normal") else None
    return {"page": page, "status": status, "q": q, "priority": priority, "offset": offset}


check("page default", parse_filter({})["page"], 1)
check("page 0", parse_filter({"page": "0"})["page"], 1)
check("page sampah", parse_filter({"page": "abc"})["page"], 1)
check("page 3 offset", parse_filter({"page": "3"})["offset"], 40)
check("status sah", parse_filter({"status": "approved"})["status"], "approved")
check("status liar", parse_filter({"status": "'; DROP TABLE x"})["status"], None)
check("q kosong", parse_filter({"q": "   "})["q"], None)
check("q panjang", parse_filter({"q": "x" * 150})["q"], None)
check("prioritas sah", parse_filter({"priority": "URGENT"})["priority"], "urgent")
check("prioritas liar", parse_filter({"priority": "paling penting"})["priority"], None)
check("prioritas kosong", parse_filter({})["priority"], None)

# ---------------------------------------------------------------------------
# 7. build_patch — hanya perubahan nyata
# ---------------------------------------------------------------------------
@dataclass
class Po:
    po_number: str = "PO/2026/00001"
    po_date: str = "2026-09-18"
    subtotal: int = 1_000_000
    tax_amount: int = 110_000
    total_amount: int = 1_110_000
    payment_terms: str | None = "NET 30"
    priority: str = "normal"


@dataclass
class Item:
    id: int
    qty: float
    unit_price: int
    line_total: int


@dataclass
class Patch:
    po_number: str | None = None
    po_date: str | None = None
    payment_terms: str | None = None
    subtotal: int | None = None
    total_amount: int | None = None
    priority: str | None = None
    items: list = field(default_factory=list)

    def empty(self) -> bool:
        return not any(
            [
                self.po_number,
                self.po_date,
                self.payment_terms,
                self.subtotal,
                self.total_amount,
                self.priority,
                self.items,
            ]
        )


def parse_rupiah(raw: str) -> int | None:
    digits = "".join(c for c in raw if c.isdigit())
    if not digits:
        return None
    return int(digits)


def build_patch(po: Po, items: list[Item], form: dict[str, str]) -> Patch:
    patch = Patch()

    def text(key):
        v = (form.get(key) or "").strip()
        return v or None

    if text("po_number") and text("po_number") != po.po_number:
        patch.po_number = text("po_number")
    if text("po_date") and text("po_date") != po.po_date:
        patch.po_date = text("po_date")
    if text("payment_terms") and text("payment_terms") != (po.payment_terms or ""):
        patch.payment_terms = text("payment_terms")
    # Prioritas manual: nilai tak dikenal ditolak, bukan diabaikan diam-diam — salah pilih
    # di sini mengubah urutan antrean seluruh tim.
    prio = text("priority")
    if prio is not None and prio not in ("urgent", "normal"):
        raise ValueError(f"Prioritas '{prio}' tidak dikenal")
    if prio is not None and prio != po.priority:
        patch.priority = prio

    for key, current in (("subtotal", po.subtotal), ("total_amount", po.total_amount)):
        v = text(key)
        if v is None:
            continue
        n = parse_rupiah(v)
        if n is not None and n != current:
            setattr(patch, key, n)

    owned = {i.id: i for i in items}
    for key, raw in form.items():
        if not key.startswith("item_"):
            continue
        rest = key[len("item_"):]
        if "_" not in rest:
            continue
        id_str, column = rest.split("_", 1)
        if not id_str.isdigit():
            continue
        item_id = int(id_str)
        if item_id not in owned or column != "qty":
            continue
        v = raw.strip()
        if not v:
            continue
        q = float(v)
        if q != owned[item_id].qty:
            patch.items.append({"id": item_id, "qty": q})
    return patch


po = Po()
item = Item(id=42, qty=10.0, unit_price=50_000, line_total=500_000)

p1 = build_patch(
    po,
    [item],
    {
        "po_number": "PO/2026/00001",
        "subtotal": "1000000",
        "item_42_qty": "10",
    },
)
check("tanpa perubahan", p1.empty(), True)

p2 = build_patch(po, [item], {"payment_terms": "NET 45", "subtotal": "1.250.000"})
check("koreksi teks", p2.payment_terms, "NET 45")
check("koreksi nominal titik ribuan", p2.subtotal, 1_250_000)

p3 = build_patch(po, [item], {"item_42_qty": "12"})
check("koreksi qty", p3.items, [{"id": 42, "qty": 12.0}])

check("prioritas sama tidak masuk patch", build_patch(po, [item], {"priority": "normal"}).empty(), True)
check("prioritas naik", build_patch(po, [item], {"priority": "urgent"}).priority, "urgent")
try:
    build_patch(po, [item], {"priority": "tinggi sekali"})
    check("prioritas tak dikenal ditolak", "tidak gagal", "ValueError")
except ValueError:
    pass

# ---------------------------------------------------------------------------
# 8. SHA-256 untuk hash token sesi
# ---------------------------------------------------------------------------
def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


check(
    "sha256 kosong",
    sha256_hex(b""),
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
)
check(
    "sha256 abc",
    sha256_hex(b"abc"),
    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
)
assert len(sha256_hex(b"x" * 55)) == 64
assert sha256_hex(b"x" * 55) != sha256_hex(b"x" * 56)

# ---------------------------------------------------------------------------
# 9. Pemeriksaan awal berkas (E6) — mirror `po_core::robustness`
# ---------------------------------------------------------------------------
MAX_FILE_BYTES = 20 * 1024 * 1024
MIN_USABLE_CHARS = 40


def sniff_kind(b: bytes) -> str | None:
    if b.startswith(b"%PDF"):
        return "pdf"
    if b.startswith(b"\x89PNG\r\n\x1a\n"):
        return "png"
    if b.startswith(b"\xff\xd8\xff"):
        return "jpeg"
    return None


def precheck(name: str, data: bytes) -> tuple[str, str]:
    """Kembalikan (kode, pesan) — meniru `Precheck` di Rust."""
    if not data:
        return "E6-EMPTY", "berkas kosong"
    if len(data) > MAX_FILE_BYTES:
        return "E6-TOO-LARGE", "melebihi batas"
    kind = sniff_kind(data)
    if kind is None:
        return "E6-UNKNOWN-TYPE", "jenis tidak dikenali"
    if kind == "pdf" and b"/Encrypt" in data[-8192:]:
        return "E6-ENCRYPTED", "pdf terenkripsi"
    if kind == "pdf" and b"%%EOF" not in data:
        return "ok", "tanpa %%EOF"
    if len(data) < 8 * 1024:
        return "ok", "sangat kecil"
    return "ok", ""


def pdf(ukuran: int) -> bytes:
    v = b"%PDF-1.4\n"
    v += b" " * max(0, ukuran - len(v) - 5)
    return v + b"%%EOF"


check("e6 kosong", precheck("a.pdf", b"")[0], "E6-EMPTY")
check("e6 besar", precheck("a.pdf", b"\0" * (MAX_FILE_BYTES + 1))[0], "E6-TOO-LARGE")
check("e6 jenis", precheck("a.docx", b"PK\x03\x04")[0], "E6-UNKNOWN-TYPE")
check("e6 pdf normal", precheck("a.pdf", pdf(200_000))[0], "ok")
check("e6 pdf normal tanpa pesan", precheck("a.pdf", pdf(200_000))[1], "")
check("e6 ekstensi bohong", precheck("a.pdf", b"\x89PNG\r\n\x1a\n" + b"\0" * 90_000)[0], "ok")
check(
    "e6 terenkripsi",
    precheck("a.pdf", pdf(100_000)[:-5] + b"/Encrypt 4 0 R\n%%EOF")[0],
    "E6-ENCRYPTED",
)
check("e6 terpotong", precheck("a.pdf", pdf(100_000)[:90_000])[1], "tanpa %%EOF")
check("e6 kecil", precheck("a.pdf", pdf(3_000))[1], "sangat kecil")
# saran teks pendek
saran = f"Hanya 12 karakter terbaca (minimal {MIN_USABLE_CHARS}). Saran: pindai ulang 300 dpi"
assert "300 dpi" in saran

# ---------------------------------------------------------------------------
# 10. Perakitan PDF pratinjau — mirror `pdf_merge`
# ---------------------------------------------------------------------------
PAGE_W, PAGE_H = 595.0, 842.0


def image_size_png(b: bytes):
    if len(b) < 24 or b[12:16] != b"IHDR":
        return None
    w = int.from_bytes(b[16:20], "big")
    h = int.from_bytes(b[20:24], "big")
    return (w, h)


def fit(w: int, h: int):
    margin = 18.0
    avw, avh = PAGE_W - 2 * margin, PAGE_H - 2 * margin
    if w == 0 or h == 0:
        return margin, margin, avw, avh
    s = min(avw / w, avh / h)
    ww, hh = w * s, h * s
    return (PAGE_W - ww) / 2, (PAGE_H - hh) / 2, ww, hh


def build_pdf(width: int, height: int) -> bytes:
    x, y, w, h = fit(width, height)
    content = f"q\n{w} 0 0 {h} {x} {y} cm\n/Im0 Do\nQ\n".encode()
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    offsets.append(len(out))
    out += b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n"
    offsets.append(len(out))
    out += b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n"
    offsets.append(len(out))
    out += (
        f"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] "
        f"/Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n"
    ).encode()
    offsets.append(len(out))
    out += f"4 0 obj\n<< /Length {len(content)} >>\nstream\n".encode() + content + b"endstream\nendobj\n"
    offsets.append(len(out))
    image = b"\xff\xd8\xff\xd9"  # isi gambar tidak penting untuk uji struktur
    out += (
        f"5 0 obj\n<< /Type /XObject /Subtype /Image /Width {width} /Height {height} "
        f"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {len(image)} >>\nstream\n"
    ).encode() + image + b"\nendstream\nendobj\n"
    xref_at = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n"
    for off in offsets:
        out += f"{off:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n".encode()
    return bytes(out)


pdf_bytes = build_pdf(100, 200)
assert pdf_bytes.startswith(b"%PDF-1.4")
for penanda in (b"/Type /Catalog", b"/Type /Pages", b"/Type /Page ", b"/Subtype /Image", b"/DCTDecode"):
    assert penanda in pdf_bytes, f"{penanda!r} hilang dari PDF rakitan"
assert b"/Width 100" in pdf_bytes and b"/Height 200" in pdf_bytes
assert pdf_bytes.rstrip().endswith(b"%%EOF")

# offset xref harus menunjuk "N 0 obj" — kesalahan paling mahal di sini
pos = pdf_bytes.index(b"startxref")
offset_xref = int(pdf_bytes[pos + 9:].split()[0])
assert pdf_bytes[offset_xref:offset_xref + 4] == b"xref"
tabel = pdf_bytes[offset_xref:].split(b"\n")
for n in range(1, 6):
    off = int(tabel[2 + n].split()[0])
    assert pdf_bytes[off:off + len(f"{n} 0 obj")] == f"{n} 0 obj".encode(), f"offset objek {n} salah"

# rasio gambar harus terjaga
x, y, w, h = fit(1000, 4000)
assert abs((1000 / 4000) - (w / h)) < 0.01
assert w <= PAGE_W and h <= PAGE_H and x >= 0 and y >= 0

# ---------------------------------------------------------------------------
# 11. Antrean unggahan (mirror `repo::pending_uploads`)
# ---------------------------------------------------------------------------
import sqlite3
import tempfile


def antrean_uji() -> int:
    """Bangun DB mini: 3 lampiran, satu sudah punya job → antrean harus 2."""
    with tempfile.NamedTemporaryFile(suffix=".db", delete=False) as f:
        path = f.name
    con = sqlite3.connect(path)
    con.executescript(
        """
        CREATE TABLE attachments (id INTEGER PRIMARY KEY, file_path TEXT, file_name TEXT, size_bytes INTEGER);
        CREATE TABLE extraction_jobs (id INTEGER PRIMARY KEY, attachment_id INTEGER);
        INSERT INTO attachments VALUES (1,'a.pdf','a.pdf',100),(2,'b.pdf','b.pdf',200),(3,'c.png','c.png',300);
        INSERT INTO extraction_jobs VALUES (1,2);
        """
    )
    con.commit()
    rows = con.execute(
        """SELECT a.id FROM attachments a
            WHERE NOT EXISTS (SELECT 1 FROM extraction_jobs j WHERE j.attachment_id = a.id)
            ORDER BY a.id ASC"""
    ).fetchall()
    con.close()
    return len(rows)


check("antrean hanya berkas tanpa job", antrean_uji(), 2)

# ---------------------------------------------------------------------------
# Ringkasan
# ---------------------------------------------------------------------------
if FAILED:
    print(f"✘ {len(FAILED)} pemeriksaan gagal:")
    for f in FAILED:
        print(f"   - {f}")
    sys.exit(1)

print("✔ seluruh pemeriksaan lulus (mirror Python)")
print("  escape HTML · badge keyakinan · cookie sesi · anti open-redirect")
print("  sanitasi nama berkas · filter daftar PO · build_patch · SHA-256 token")
print("  precheck E6 · perakitan PDF pratinjau · antrean unggahan")
print()
print("  Catatan: ini bukan pengganti `cargo test`. Yang diperiksa hanya logika murni;")
print("  tipe, kepemilikan (borrow), dan integrasi Axum tetap harus diuji di laptop.")
