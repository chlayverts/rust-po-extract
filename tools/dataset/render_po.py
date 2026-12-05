"""Model & renderer dokumen Purchase Order sintetis.

Modul ini memisahkan "kenyataan" (data PO) dari "penampakan" (PDF/gambar),
sehingga ground truth tidak pernah bergantung pada pembacaan ulang dokumen.

  PoDocument  -> kebenaran (dipakai untuk expected.json)
  fpdf/reportlab renderer -> dokumen (dipakai sebagai input OCR)

Dependensi: reportlab, Pillow. Tidak ada dependensi AI.
"""

from __future__ import annotations

import hashlib
import io
import random
from dataclasses import dataclass, field, asdict
from datetime import date, timedelta
from typing import Optional

BULAN_ID = [
    "Januari", "Februari", "Maret", "April", "Mei", "Juni",
    "Juli", "Agustus", "September", "Oktober", "November", "Desember",
]
BULAN_ABBR = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun",
    "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
]

# ---------------------------------------------------------------------------
# Master data sintetis
# ---------------------------------------------------------------------------

VENDORS = [
    ("PT Sinar Abadi Teknik", "01.234.567.8-012.000", "Jl. Industri Raya No. 12, Tangerang", "sales@sinarabadi.co.id", "021-5550123"),
    ("CV Mitra Listrik Nusantara", "02.345.678.9-013.000", "Jl. Gatot Subroto No. 88, Jakarta Selatan", "order@mitralistrik.co.id", "021-5550987"),
    ("PT Karya Baja Sentosa", "03.456.789.0-014.000", "Kawasan Industri Jababeka Blok C-7, Bekasi", "marketing@karyabaja.co.id", "021-8930112"),
    ("UD Sumber Makmur", "04.567.890.1-015.000", "Jl. Raya Serpong Km. 7, Tangerang Selatan", "sumbermakmur@gmail.com", "021-7561234"),
    ("PT Digital Sarana Prima", "05.678.901.2-016.000", "Jl. Kuningan Barat No. 5, Jakarta Selatan", "procurement@digitalsarana.id", "021-5201122"),
    ("CV Anugrah Teknik Mandiri", "06.789.012.3-017.000", "Jl. Pahlawan No. 45, Depok", "anugrahteknik@yahoo.com", "021-7788456"),
    ("PT Global Office Supply", "07.890.123.4-018.000", "Jl. Panjang Arteri No. 21, Jakarta Barat", "cs@globaloffice.co.id", "021-5801234"),
    ("PT Sentra Komputer Indonesia", "08.901.234.5-019.000", "Mangga Dua Mall Lt. 3 Blok A-12, Jakarta Utara", "sales@sentrakomputer.co.id", "021-6123456"),
]

BUYERS = [
    ("PT Nusantara Jaya", "09.012.345.6-020.000", "Jl. Sudirman Kav. 52, Jakarta Selatan"),
    ("PT Prima Karya Utama", "10.123.456.7-021.000", "Jl. TB Simatupang No. 18, Jakarta Selatan"),
    ("PT Mitra Niaga Nusantara", "11.234.567.8-022.000", "Jl. Gatot Subroto No. 27, Jakarta Selatan"),
]

# (nama, satuan, harga dasar, variasi)
CATALOG = {
    "elektrikal": [
        ("Kabel NYM 2x1.5 mm", "meter", 12_500),
        ("Kabel NYA 1x2.5 mm", "roll", 415_000),
        ("MCB 10A Schneider", "pcs", 85_000),
        ("MCB 16A Schneider", "pcs", 92_000),
        ("Panel Distribusi 12 MCB", "unit", 1_850_000),
        ("Lampu LED 18W Philips", "pcs", 62_000),
        ("Saklar Ganda Panasonic", "pcs", 38_500),
        ("Stop Kontak 4 Lubang", "pcs", 65_000),
        ("Kontaktor 25A", "pcs", 285_000),
        ("Terminal Block 10 Way", "pcs", 42_000),
    ],
    "atk": [
        ("Kertas HVS A4 80gr", "rim", 52_000),
        ("Pulpen Gel Hitam", "lusin", 84_000),
        ("Map Plastik Folio", "pak", 28_500),
        ("Stapler Medium", "pcs", 45_000),
        ("Tinta Printer Hitam 003", "pcs", 78_000),
        ("Ordner Bantex Folio", "pcs", 39_000),
        ("Sticky Notes 3x3", "pak", 18_500),
        ("Spidol Whiteboard", "lusin", 96_000),
    ],
    "it": [
        ("Laptop Core i5 14 inch", "unit", 9_750_000),
        ("Monitor LED 24 inch", "unit", 1_650_000),
        ("Keyboard Mekanik USB", "pcs", 485_000),
        ("Mouse Wireless Logitech", "pcs", 215_000),
        ("SSD NVMe 512GB", "pcs", 720_000),
        ("RAM DDR4 8GB", "pcs", 395_000),
        ("Printer Laser Mono", "unit", 2_450_000),
        ("Router WiFi 6", "unit", 890_000),
        ("UPS 1200VA", "unit", 1_150_000),
        ("Webcam Full HD", "pcs", 425_000),
    ],
    "kebersihan": [
        ("Sabun Cuci Tangan 5L", "jerigen", 87_000),
        ("Tisu Gulung", "dus", 145_000),
        ("Pembersih Lantai 4L", "jerigen", 68_000),
        ("Kantong Sampah Besar", "pak", 32_000),
        ("Sapu Ijuk", "pcs", 24_000),
        ("Pel Microfiber", "pcs", 45_000),
    ],
}

# Satuan tercetak -> satuan kanonik yang dipakai ground truth.
# Ground truth sengaja memakai bentuk kanonik karena `po-core` juga menormalkan
# ("buah" -> "pcs", "mtr" -> "meter"), sehingga perbandingan evaluasi adil.
UOM_CANONICAL = {
    "meter": "meter", "mtr": "meter", "m": "meter",
    "pcs": "pcs", "pc": "pcs", "buah": "pcs",
    "unit": "unit", "units": "unit",
    "roll": "roll", "rol": "roll",
    "rim": "rim",
    "lusin": "lusin", "dz": "lusin",
    "pak": "pack", "pack": "pack",
    "dus": "box", "box": "box",
    "jerigen": "jerigen", "jrg": "jerigen",
}

UOM_ALIASES = {
    "meter": ["meter", "mtr", "m"],
    "pcs": ["pcs", "pc", "buah"],
    "unit": ["unit", "units"],
    "roll": ["roll", "rol"],
    "rim": ["rim"],
    "lusin": ["lusin", "dz"],
    "pak": ["pak", "pack"],
    "dus": ["dus", "box"],
    "jerigen": ["jerigen", "jrg"],
}

PAYMENT_TERMS = [
    "30 hari setelah invoice",
    "14 hari setelah invoice",
    "Cash Before Delivery",
    "50% DP, 50% setelah barang diterima",
    "Net 45 hari",
    "COD",
]

# Penanda prioritas dokumen. Nilainya ditulis apa adanya ke dokumen **dan** ke ground
# truth (`to_ground_truth`), sehingga sistem yang membaca labelnya bisa dibandingkan
# dengan kebenaran tanpa perantara.
#
# `normal` sengaja tetap dicetak sebagai baris "Prioritas : Normal" — bukan dikosongkan —
# supaya keputusan "tidak mendesak" pun punya bukti di dokumen, bukan hanya kesimpulan
# dari tidak adanya tanda. Yang membedakan dokumen mendesak adalah **banner** di atas
# judul; itu sinyal yang juga terlihat oleh manusia saat memindai tumpukan kertas.
PRIORITY_NORMAL = "normal"
PRIORITY_URGENT = "urgent"

PRIORITY_LABEL = {
    PRIORITY_NORMAL: "Normal",
    PRIORITY_URGENT: "SEGERA (mendesak)",
}

PRIORITY_BANNER = "*** SEGERA - PRIORITAS TINGGI ***"

NOTE_POOL = [
    "Barang dikirim dalam keadaan baik dan berfungsi.",
    "Harga sudah termasuk ongkos kirim ke alamat pemesan.",
    "Mohon cantumkan nomor PO pada setiap dokumen pengiriman.",
    "Garansi resmi 1 tahun untuk semua unit.",
    "Pengiriman paling lambat 7 hari kerja setelah PO diterima.",
    "Barang disertai faktur pajak resmi.",
]


# ---------------------------------------------------------------------------
# Model dokumen
# ---------------------------------------------------------------------------

@dataclass
class Item:
    line_no: int
    description: str
    qty: float
    unit: str          # satuan seperti TERCETAK di dokumen (mis. "buah", "mtr")
    unit_price: int
    line_total: int

    @property
    def unit_canonical(self) -> str:
        return UOM_CANONICAL.get(self.unit.strip().lower(), self.unit.strip().lower())


@dataclass
class PoDocument:
    po_number: str
    po_date: date
    supplier_name: str
    supplier_npwp: str
    supplier_address: str
    supplier_email: str
    supplier_phone: str
    buyer_name: str
    buyer_npwp: str
    buyer_address: str
    items: list[Item] = field(default_factory=list)
    subtotal: int = 0
    tax_rate: float = 0.11
    tax_amount: int = 0
    shipping: int = 0
    discount: int = 0
    total_amount: int = 0
    currency: str = "IDR"
    payment_terms: str = ""
    delivery_date: Optional[date] = None
    priority: str = PRIORITY_NORMAL
    notes: Optional[str] = None

    # --- format tampilan ------------------------------------------------
    def fmt_rupiah(self, v: int) -> str:
        return f"{v:,}".replace(",", ".")

    def fmt_date_long(self) -> str:
        return f"{self.po_date.day} {BULAN_ID[self.po_date.month - 1]} {self.po_date.year}"

    def fmt_date_short(self) -> str:
        return f"{self.po_date.day:02d}/{self.po_date.month:02d}/{self.po_date.year}"

    def fmt_qty(self, q: float) -> str:
        return str(int(q)) if float(q).is_integer() else f"{q:g}".replace(".", ",")

    # --- ground truth ---------------------------------------------------
    def to_ground_truth(self) -> dict:
        """Bentuk JSON yang sama dengan skema `RawExtraction` (docs/03 §2).

        Semua nilai SUDAH ternormalisasi (integer rupiah, ISO date, NPWP bertitik),
        karena itulah yang dibandingkan dengan keluaran `po-core`, bukan teks mentah.
        """
        return {
            "po_number": self.po_number,
            "po_date": self.po_date.isoformat(),
            "supplier": {
                "name": self.supplier_name,
                "npwp": self.supplier_npwp,
                "address": self.supplier_address,
                "email": self.supplier_email,
                "phone": self.supplier_phone,
            },
            "buyer": {"name": self.buyer_name, "npwp": self.buyer_npwp},
            "items": [
                {
                    "line_no": it.line_no,
                    "description": it.description,
                    "qty": it.qty,
                    "unit": it.unit_canonical,
                    "unit_price": it.unit_price,
                    "line_total": it.line_total,
                }
                for it in self.items
            ],
            "subtotal": self.subtotal,
            "tax_rate": round(self.tax_rate, 2),
            "tax_amount": self.tax_amount,
            "shipping": self.shipping,
            "discount": self.discount,
            "total_amount": self.total_amount,
            "currency": self.currency,
            "payment_terms": self.payment_terms,
            "delivery_date": self.delivery_date.isoformat() if self.delivery_date else None,
            "notes": self.notes,
            "priority": self.priority,
        }

    # --- SQL ------------------------------------------------------------
    def to_sql(self, supplier_ref, created_by: int = 2) -> str:
        """`supplier_ref` boleh berupa angka id atau ekspresi SQL seperti
        `(SELECT id FROM suppliers WHERE npwp = '...')`."""
        esc = lambda s: (s or "").replace("'", "''")
        delivery = f"'{self.delivery_date.isoformat()}'" if self.delivery_date else "NULL"
        notes = f"'{esc(self.notes)}'" if self.notes else "NULL"
        return f"""-- {self.po_number} — {self.supplier_name}
INSERT INTO purchase_orders
  (po_number, po_date, supplier_id, buyer_name, buyer_npwp, subtotal, tax_rate,
   tax_amount, shipping, discount, total_amount, currency, payment_terms,
   delivery_date, notes, priority, status, created_by)
VALUES
  ('{esc(self.po_number)}', '{self.po_date.isoformat()}', {supplier_ref},
   '{esc(self.buyer_name)}', '{esc(self.buyer_npwp)}', {self.subtotal}, {self.tax_rate},
   {self.tax_amount}, {self.shipping}, {self.discount}, {self.total_amount},
   '{self.currency}', '{esc(self.payment_terms)}', {delivery}, {notes},
   '{self.priority}', 'approved', {created_by});
"""

    def to_items_sql(self, po_id_expr: str) -> str:
        esc = lambda s: (s or "").replace("'", "''")
        rows = ",\n".join(
            f"  ({po_id_expr}, {it.line_no}, '{esc(it.description)}', {it.qty}, "
            f"'{esc(it.unit)}', {it.unit_price}, {it.line_total})"
            for it in self.items
        )
        return (
            "INSERT INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total) VALUES\n"
            + rows
            + ";\n"
        )


# ---------------------------------------------------------------------------
# Generator
# ---------------------------------------------------------------------------

def _round_thousand(v: float) -> int:
    """Bulatkan ke ribuan terdekat (harga PO realistis tidak pernah 12.347)."""
    return int(round(v / 1000.0)) * 1000


def generate_document(
    rng: random.Random,
    index: int,
    *,
    tax_rate: float = 0.11,
    with_discount: bool = False,
    with_shipping: bool = False,
    priority: str = PRIORITY_NORMAL,
) -> PoDocument:
    vendor = rng.choice(VENDORS)
    buyer = rng.choice(BUYERS)
    category = rng.choice(list(CATALOG.keys()))
    n_items = rng.randint(1, 8)

    po_year = 2026
    po_month = rng.randint(1, 11)
    po_day = rng.randint(1, 28)
    po_date = date(po_year, po_month, po_day)

    po_number = f"PO/{po_year}/{index:05d}"

    items: list[Item] = []
    catalog = rng.sample(CATALOG[category], k=min(n_items, len(CATALOG[category])))
    for i, (name, unit, base_price) in enumerate(catalog, start=1):
        if unit == "unit":
            qty = float(rng.randint(1, 10))
        elif unit in ("rim", "dus", "roll"):
            qty = float(rng.randint(2, 40))
        elif unit == "lusin":
            qty = float(rng.randint(1, 25))
        else:
            qty = float(rng.choice([5, 10, 12, 20, 24, 50, 100, 150, 200]))

        # variasi harga ±12%, dibulatkan ke ribuan
        unit_price = _round_thousand(base_price * rng.uniform(0.88, 1.12))
        if unit_price == 0:
            unit_price = base_price
        line_total = int(round(qty * unit_price))

        # alias satuan secara acak agar OCR/normalisasi teruji
        shown_unit = rng.choice(UOM_ALIASES.get(unit, [unit]))

        items.append(
            Item(
                line_no=i,
                description=name,
                qty=qty,
                unit=shown_unit,
                unit_price=unit_price,
                line_total=line_total,
            )
        )

    subtotal = sum(it.line_total for it in items)
    discount = 0
    if with_discount:
        discount = _round_thousand(subtotal * rng.uniform(0.01, 0.05))
    shipping = 0
    if with_shipping:
        shipping = _round_thousand(rng.uniform(25_000, 350_000))

    taxable = subtotal - discount
    tax_amount = int(round(taxable * tax_rate))
    total = taxable + tax_amount + shipping

    # Dokumen mendesak meminta pengiriman lebih cepat. Bukan hiasan: kalau tanggal
    # kirim dokumen mendesak sama saja dengan dokumen biasa, tidak ada satu pun field
    # selain label prioritas yang membedakan keduanya — dan pembaca laporan berhak
    # bertanya apakah "mendesak" hanya tempelan teks.
    if priority == PRIORITY_URGENT:
        delivery = po_date + timedelta(days=rng.randint(1, 5))
    else:
        delivery = po_date + timedelta(days=rng.randint(3, 21))

    return PoDocument(
        po_number=po_number,
        po_date=po_date,
        supplier_name=vendor[0],
        supplier_npwp=vendor[1],
        supplier_address=vendor[2],
        supplier_email=vendor[3],
        supplier_phone=vendor[4],
        buyer_name=buyer[0],
        buyer_npwp=buyer[1],
        buyer_address=buyer[2],
        items=items,
        subtotal=subtotal,
        tax_rate=tax_rate,
        tax_amount=tax_amount,
        shipping=shipping,
        discount=discount,
        total_amount=total,
        payment_terms=rng.choice(PAYMENT_TERMS),
        delivery_date=delivery,
        notes=rng.choice(NOTE_POOL) if rng.random() < 0.5 else None,
        priority=priority,
    )


# ---------------------------------------------------------------------------
# Render PDF (reportlab)
# ---------------------------------------------------------------------------

def render_pdf(doc: PoDocument, *, variant: str = "clean", seed: int = 0) -> bytes:
    """Hasilkan PDF satu halaman. `variant` menentukan tanggal & label pajak.

    Variasi ini sengaja dibuat untuk menguji normalisasi:
      clean   : '20 November 2026', 'PPN 11%'
      short   : '20/11/2026',       'PPN 11%'
      formal  : '20 Nop 2026',      'PPN 12% (DPP Nilai Lain)'
      english : 'November 20, 2026', 'VAT 11%'
    """
    from reportlab.lib.pagesizes import A4
    from reportlab.lib.units import mm
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf, pagesize=A4)
    width, height = A4
    left = 18 * mm
    right = width - 18 * mm
    y = height - 20 * mm

    def money(v: int) -> str:
        return doc.fmt_rupiah(v)

    # --- kop supplier ---
    c.setFont("Helvetica-Bold", 13)
    c.drawString(left, y, doc.supplier_name)
    y -= 5 * mm
    c.setFont("Helvetica", 8.5)
    c.drawString(left, y, doc.supplier_address)
    y -= 4 * mm
    c.drawString(left, y, f"Telp. {doc.supplier_phone}   Email: {doc.supplier_email}")
    y -= 4 * mm
    c.drawString(left, y, f"NPWP: {doc.supplier_npwp}")
    y -= 6 * mm

    c.setLineWidth(1.2)
    c.line(left, y, right, y)
    y -= 8 * mm

    # Banner prioritas di atas judul: satu-satunya sinyal yang terlihat saat orang
    # memindai tumpukan berkas. Huruf kapital + bingkai dibuat agar tetap terbaca pada
    # kategori foto/rusak, tempat teks kecil paling dulu hilang.
    if doc.priority == PRIORITY_URGENT:
        c.setLineWidth(1.2)
        c.rect(left, y - 4 * mm, right - left, 7 * mm)
        c.setFont("Helvetica-Bold", 12)
        c.drawCentredString(width / 2, y - 1 * mm, PRIORITY_BANNER)
        y -= 12 * mm

    c.setFont("Helvetica-Bold", 15)
    c.drawCentredString(width / 2, y, "PURCHASE ORDER")
    y -= 8 * mm

    # --- info PO ---
    c.setFont("Helvetica", 9)
    if variant == "short":
        date_line = doc.fmt_date_short()
    elif variant == "formal":
        date_line = f"{doc.po_date.day} {BULAN_ABBR[doc.po_date.month - 1]} {doc.po_date.year}"
    elif variant == "english":
        date_line = f"{BULAN_ID[doc.po_date.month - 1]} {doc.po_date.day}, {doc.po_date.year}"
    else:
        date_line = doc.fmt_date_long()

    info = [
        ("No. PO", doc.po_number),
        ("Tanggal", date_line),
        ("Kepada", doc.supplier_name),
        ("Prioritas", PRIORITY_LABEL[doc.priority]),
    ]
    for label, value in info:
        c.setFont("Helvetica-Bold", 9)
        c.drawString(left, y, f"{label}")
        c.setFont("Helvetica", 9)
        c.drawString(left + 28 * mm, y, f": {value}")
        y -= 5 * mm

    y -= 3 * mm
    c.setFont("Helvetica-Bold", 9)
    c.drawString(left, y, "Dari")
    c.setFont("Helvetica", 9)
    c.drawString(left + 28 * mm, y, f": {doc.buyer_name}")
    y -= 5 * mm
    c.setFont("Helvetica", 9)
    c.drawString(left + 28 * mm, y, f"  {doc.buyer_address}")
    y -= 8 * mm

    # --- tabel item ---
    # Kolom dihitung dari lebar konten agar tidak berdempetan (penting: harga dan
    # jumlah yang menempel akan menyatu saat diekstrak OCR sehingga menimbulkan
    # error E-SEG yang sebenarnya berasal dari tata letak, bukan dari OCR).
    content_w = right - left
    col_no = left
    col_desc = left + content_w * 0.05
    col_qty_right = left + content_w * 0.55
    col_unit = left + content_w * 0.60
    col_price_right = left + content_w * 0.90
    col_total = right

    def header_row(yy: float) -> float:
        c.setFont("Helvetica-Bold", 8.5)
        c.drawString(col_no, yy, "No")
        c.drawString(col_desc, yy, "Deskripsi")
        c.drawRightString(col_qty_right, yy, "Qty")
        c.drawString(col_unit, yy, "Satuan")
        c.drawRightString(col_price_right, yy, "Harga Satuan")
        c.drawRightString(col_total, yy, "Jumlah")
        yy -= 2 * mm
        c.setLineWidth(0.6)
        c.line(left, yy, right, yy)
        return yy - 5 * mm

    y = header_row(y)
    c.setFont("Helvetica", 8.5)
    for it in doc.items:
        if y < 60 * mm:  # pindah halaman
            c.showPage()
            y = header_row(height - 25 * mm)
            c.setFont("Helvetica", 8.5)
        c.drawString(col_no, y, str(it.line_no))
        desc = it.description if len(it.description) <= 34 else it.description[:31] + "..."
        c.drawString(col_desc, y, desc)
        c.drawRightString(col_qty_right, y, doc.fmt_qty(it.qty))
        c.drawString(col_unit, y, it.unit)
        c.drawRightString(col_price_right, y, money(it.unit_price))
        c.drawRightString(col_total, y, money(it.line_total))
        y -= 5.5 * mm

    c.setLineWidth(0.6)
    c.line(left, y + 1.5 * mm, right, y + 1.5 * mm)
    y -= 6 * mm

    # --- ringkasan ---
    label_x = right - 70 * mm
    value_x = right
    summary = [("Subtotal", doc.subtotal)]
    if doc.discount:
        summary.append(("Diskon", -doc.discount))
    if variant == "formal":
        summary.append(("PPN 12% (DPP Nilai Lain)", doc.tax_amount))
    elif variant == "english":
        summary.append(("VAT 11%", doc.tax_amount))
    else:
        summary.append((f"PPN {int(doc.tax_rate * 100)}%", doc.tax_amount))
    if doc.shipping:
        summary.append(("Ongkos Kirim", doc.shipping))

    for label, value in summary:
        c.setFont("Helvetica", 9)
        c.drawString(label_x, y, f"{label}")
        c.drawRightString(value_x, y, money(abs(value)))
        y -= 5.5 * mm

    c.setFont("Helvetica-Bold", 10)
    c.drawString(label_x, y, "TOTAL")
    c.drawRightString(value_x, y, f"Rp {money(doc.total_amount)}")
    y -= 10 * mm

    # --- syarat & catatan ---
    c.setFont("Helvetica", 8.5)
    c.drawString(left, y, f"Syarat Pembayaran : {doc.payment_terms}")
    y -= 4.5 * mm
    if doc.delivery_date:
        c.drawString(left, y, f"Tanggal Pengiriman: {doc.delivery_date.strftime('%d/%m/%Y')}")
        y -= 4.5 * mm
    if doc.notes:
        c.drawString(left, y, f"Catatan           : {doc.notes}")
        y -= 4.5 * mm

    # --- tanda tangan ---
    y -= 12 * mm
    c.drawString(left + 10 * mm, y, "Dibuat oleh,")
    c.drawString(right - 50 * mm, y, "Disetujui oleh,")
    y -= 18 * mm
    c.drawString(left + 10 * mm, y, "( ........................... )")
    c.drawString(right - 50 * mm, y, "( ........................... )")

    c.setFont("Helvetica-Oblique", 6.5)
    c.drawString(left, 12 * mm, "Dokumen sintetis untuk penelitian - bukan transaksi nyata.")
    c.showPage()
    c.save()
    return buf.getvalue()


# ---------------------------------------------------------------------------
# Degradasi gambar untuk kategori "foto HP" dan "rusak" (Pillow)
# ---------------------------------------------------------------------------

def render_png(doc: PoDocument, *, variant: str = "clean", dpi: int = 150) -> bytes:
    """Render langsung ke PNG tanpa perantara PDF (lebih andal lintas sistem).

    Memakai Pillow untuk menggambar teks baris per baris; tata letak mengikuti
    struktur yang sama dengan render_pdf sehingga keduanya bisa dibandingkan.
    """
    from PIL import Image, ImageDraw, ImageFont

    scale = dpi / 72.0
    W = int(595 * scale)   # A4 @ 72dpi = 595x842 pt
    H = int(842 * scale)
    img = Image.new("RGB", (W, H), "white")
    d = ImageDraw.Draw(img)

    font_dir = "/usr/share/fonts/truetype/dejavu"
    try:
        f_reg = ImageFont.truetype(f"{font_dir}/DejaVuSans.ttf", int(9 * scale))
        f_bold = ImageFont.truetype(f"{font_dir}/DejaVuSans-Bold.ttf", int(9 * scale))
        f_title = ImageFont.truetype(f"{font_dir}/DejaVuSans-Bold.ttf", int(15 * scale))
        f_brand = ImageFont.truetype(f"{font_dir}/DejaVuSans-Bold.ttf", int(13 * scale))
    except OSError:  # pragma: no cover - fallback bila font tidak ada
        f_reg = f_bold = f_title = f_brand = ImageFont.load_default()

    m = 18 * scale
    left, right = m, W - m
    y = 20 * scale

    def text(x, yy, s, font=None, anchor=None):
        d.text((x, yy), s, fill="black", font=font or f_reg, anchor=anchor)

    money = lambda v: f"{v:,}".replace(",", ".")

    text(left, y, doc.supplier_name, f_brand)
    y += 16 * scale
    text(left, y, doc.supplier_address)
    y += 12 * scale
    text(left, y, f"Telp. {doc.supplier_phone}   Email: {doc.supplier_email}")
    y += 12 * scale
    text(left, y, f"NPWP: {doc.supplier_npwp}")
    y += 18 * scale

    d.line([(left, y), (right, y)], fill="black", width=max(1, int(1.2 * scale)))
    y += 22 * scale

    if doc.priority == PRIORITY_URGENT:
        x0, y0 = left, y - 4 * scale
        x1, y1 = right, y + 14 * scale
        d.rectangle([x0, y0, x1, y1], outline="black", width=max(1, int(1.2 * scale)))
        text(W / 2, y, PRIORITY_BANNER, f_brand, anchor="ma")
        y += 26 * scale

    text(W / 2, y, "PURCHASE ORDER", f_title, anchor="ma")
    y += 22 * scale

    if variant == "short":
        date_line = doc.fmt_date_short()
    elif variant == "formal":
        date_line = f"{doc.po_date.day} {BULAN_ABBR[doc.po_date.month - 1]} {doc.po_date.year}"
    elif variant == "english":
        date_line = f"{BULAN_ID[doc.po_date.month - 1]} {doc.po_date.day}, {doc.po_date.year}"
    else:
        date_line = doc.fmt_date_long()

    rows = [
        ("No. PO", doc.po_number),
        ("Tanggal", date_line),
        ("Kepada", doc.supplier_name),
        ("Dari", doc.buyer_name),
        ("Prioritas", PRIORITY_LABEL[doc.priority]),
    ]
    for label, value in rows:
        text(left, y, label, f_bold)
        text(left + 28 * scale * 2.2, y, f": {value}")
        y += 14 * scale

    y += 10 * scale

    # Kolom dihitung sebagai persentase lebar konten — sama dengan render_pdf
    # agar kedua renderer menghasilkan tata letak yang setara dan header tidak bertabrakan.
    cw = right - left
    x_no = left
    x_desc = left + cw * 0.05
    x_qty = left + cw * 0.55
    x_unit = left + cw * 0.60
    x_price = left + cw * 0.90
    x_total = right

    def header(yy):
        text(x_no, yy, "No", f_bold)
        text(x_desc, yy, "Deskripsi", f_bold)
        text(x_qty, yy, "Qty", f_bold, anchor="ra")
        text(x_unit, yy, "Satuan", f_bold)
        text(x_price, yy, "Harga Satuan", f_bold, anchor="ra")
        text(x_total, yy, "Jumlah", f_bold, anchor="ra")
        d.line([(left, yy + 12 * scale), (right, yy + 12 * scale)], fill="black", width=1)
        return yy + 20 * scale

    y = header(y)
    for it in doc.items:
        if y > H - 150 * scale:
            img = img.crop((0, 0, W, int(y)))  # potong halaman pertama bila terlalu panjang
            break
        text(x_no, y, str(it.line_no))
        text(x_desc, y, it.description[:36])
        text(x_qty, y, doc.fmt_qty(it.qty), anchor="ra")
        text(x_unit, y, it.unit)
        text(x_price, y, money(it.unit_price), anchor="ra")
        text(x_total, y, money(it.line_total), anchor="ra")
        y += 15 * scale

    d.line([(left, y + 3 * scale), (right, y + 3 * scale)], fill="black", width=1)
    y += 18 * scale

    summary = [("Subtotal", doc.subtotal)]
    if doc.discount:
        summary.append(("Diskon", doc.discount))
    if variant == "formal":
        summary.append(("PPN 12% (DPP Nilai Lain)", doc.tax_amount))
    elif variant == "english":
        summary.append(("VAT 11%", doc.tax_amount))
    else:
        summary.append((f"PPN {int(doc.tax_rate * 100)}%", doc.tax_amount))
    if doc.shipping:
        summary.append(("Ongkos Kirim", doc.shipping))

    label_x = right - 210 * scale
    for label, value in summary:
        text(label_x, y, label)
        text(x_total, y, money(value), anchor="ra")
        y += 15 * scale

    text(label_x, y, "TOTAL", f_bold)
    text(x_total, y, f"Rp {money(doc.total_amount)}", f_bold, anchor="ra")
    y += 26 * scale

    text(left, y, f"Syarat Pembayaran : {doc.payment_terms}")
    y += 13 * scale
    if doc.notes:
        text(left, y, f"Catatan           : {doc.notes}")
        y += 13 * scale

    out = io.BytesIO()
    img.save(out, format="PNG")
    return out.getvalue()


def _crop_to_content(img, margin: int = 20):
    """Potong margin putih di sekeliling dokumen (meniru foto yang mengikuti tepi kertas)."""
    from PIL import Image, ImageChops

    bg = Image.new("RGB", img.size, "white")
    diff = ImageChops.difference(img, bg)
    bbox = diff.getbbox()
    if not bbox:
        return img
    w, h = img.size
    left = max(0, bbox[0] - margin)
    top = max(0, bbox[1] - margin)
    right = min(w, bbox[2] + margin)
    bottom = min(h, bbox[3] + margin)
    return img.crop((left, top, right, bottom))


def degrade_photo(png_bytes: bytes, *, rng: random.Random, severity: str = "medium") -> bytes:
    """Simulasikan foto dokumen dari HP: miring, bayangan, blur, noise JPEG."""
    from PIL import Image, ImageFilter, ImageEnhance, ImageDraw

    img = Image.open(io.BytesIO(png_bytes)).convert("RGB")
    img = _crop_to_content(img, margin=24)

    angle = rng.uniform(-2.0, 2.0) if severity != "high" else rng.uniform(-4.0, 4.0)
    img = img.rotate(angle, expand=True, fillcolor="white", resample=Image.BICUBIC)

    # gradasi bayangan dari satu sisi
    shade = Image.new("L", img.size, 0)
    ds = ImageDraw.Draw(shade)
    w, h = img.size
    side = rng.choice(["left", "right", "top", "bottom"])
    for i in range(0, int(w * 0.35)):
        alpha = int(90 * (1 - i / (w * 0.35)))
        if side == "left":
            ds.rectangle([i, 0, i + 1, h], fill=alpha)
        elif side == "right":
            ds.rectangle([w - i, 0, w - i + 1, h], fill=alpha)
        elif side == "top" and i < h:
            ds.rectangle([0, i, w, i + 1], fill=alpha)
        elif side == "bottom" and i < h:
            ds.rectangle([0, h - i, w, h - i + 1], fill=alpha)
    img = Image.composite(Image.new("RGB", img.size, (60, 60, 60)), img, shade.point(lambda v: v))

    # blur & kontras
    blur = 1.2 if severity == "medium" else 2.0
    img = img.filter(ImageFilter.GaussianBlur(radius=blur))
    img = ImageEnhance.Contrast(img).enhance(0.85 if severity == "medium" else 0.7)
    img = ImageEnhance.Brightness(img).enhance(0.95)

    out = io.BytesIO()
    img.save(out, format="JPEG", quality=62 if severity == "medium" else 42)
    return out.getvalue()


def degrade_broken(png_bytes: bytes, *, rng: random.Random) -> bytes:
    """Simulasikan dokumen rusak: kontras rendah ekstrem, kabur, sebagian terpotong."""
    from PIL import Image, ImageFilter

    img = Image.open(io.BytesIO(png_bytes)).convert("RGB")
    img = _crop_to_content(img, margin=18)
    img = img.filter(ImageFilter.GaussianBlur(radius=3.5))

    # terang-kan seluruh gambar agar tulisan nyaris hilang
    from PIL import ImageEnhance
    img = ImageEnhance.Brightness(img).enhance(1.55)
    img = ImageEnhance.Contrast(img).enhance(0.35)

    # potong sebagian bawah (hilangnya area total pembayaran)
    w, h = img.size
    crop_h = int(h * rng.uniform(0.55, 0.75))
    img = img.crop((0, 0, w, crop_h))

    out = io.BytesIO()
    img.save(out, format="JPEG", quality=38)
    return out.getvalue()


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()
