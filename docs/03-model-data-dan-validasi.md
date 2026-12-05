# 03 — Model Data, Skema PO, dan Aturan Validasi

## 1. Entitas Domain

```mermaid
erDiagram
    USERS ||--o{ PURCHASE_ORDERS : membuat
    SUPPLIERS ||--o{ PURCHASE_ORDERS : menerima
    PURCHASE_ORDERS ||--|{ PO_ITEMS : memiliki
    PURCHASE_ORDERS ||--o{ EXTRACTION_JOBS : berasal_dari
    EXTRACTION_JOBS ||--o{ EXTRACTION_FIELDS : menghasilkan
    EXTRACTION_JOBS ||--o{ AUDIT_ENTRIES : dicatat
    PURCHASE_ORDERS ||--o{ ATTACHMENTS : dilampiri

    USERS { int id PK  text email  text role  text password_hash }
    SUPPLIERS { int id PK  text name  text npwp  text address  text email  text phone }
    PURCHASE_ORDERS { int id PK  text po_number  date po_date  int supplier_id  numeric subtotal  numeric tax_amount  numeric total_amount  text status  int created_by }
    PO_ITEMS { int id PK  int po_id  text description  numeric qty  text unit  numeric unit_price  numeric line_total }
    EXTRACTION_JOBS { int id PK  int po_id  text file_path  text sha256  text engine  text llm_model  text status  real overall_confidence  int tokens_used  int latency_ms }
    EXTRACTION_FIELDS { int id PK  int job_id  text field_path  text raw_value  text normalized_value  real confidence  int page  real bbox_x0  real bbox_y0  real bbox_x1  real bbox_y1 }
    AUDIT_ENTRIES { int id PK  int job_id  int user_id  text field_path  text machine_value  text final_value  timestamptz created_at }
```

DDL lengkap ada di `db/schema.sql`.

### 1.1 Prioritas dokumen (migrasi 0003)

`PURCHASE_ORDERS` mendapat dua kolom, **bukan satu**:

| Kolom | Isi | Dipakai untuk |
|---|---|---|
| `priority` | `normal` \| `urgent` | filter & urutan antrean (`(priority='urgent') DESC, po_date DESC`) |
| `priority_source` | `dokumen` \| `manual` \| `dataset` \| NULL | memeriksa dari mana label itu berasal |

Alasannya kejujuran pengukuran: presisi deteksi prioritas (E7) hanya boleh dihitung dari
baris ber-`priority_source = 'dokumen'`. Bila asal tidak dicatat, "deteksi berhasil" bisa
berarti operator sudah menandainya lebih dulu — dan angka E7 menjadi tidak bermakna.

Keputusan diambil `po_core::priority::decide(label_llm, teks_dokumen)` dengan lima hasil:
`Sepakat`, `DariLlm`, `DariDokumen`, `TanpaPenanda` (→ sumber `TidakDiketahui`), dan
`Konflik`. `Konflik` tidak dipaksa menjadi salah satu nilai; ia disimpan sebagai temuan
sehingga bisa dilaporkan, bukan disembunyikan.

## 2. Skema JSON hasil ekstraksi (kontrak LLM ↔ aplikasi)

Ini **kontrak paling penting** di skripsi ini. Semua prompt, validasi, dan pengujian merujuk ke sini.

```json
{
  "po_number": "PO/2026/00123",
  "po_date": "2026-11-20",
  "supplier": {
    "name": "PT Sinar Abadi Teknik",
    "npwp": "01.234.567.8-012.000",
    "address": "Jl. Industri Raya No. 12, Tangerang",
    "email": "sales@sinarabadi.co.id",
    "phone": "021-5550123"
  },
  "buyer": {
    "name": "PT Nusantara Jaya",
    "npwp": "05.987.654.3-011.000"
  },
  "items": [
    {
      "line_no": 1,
      "description": "Kabel NYM 2x1.5 mm",
      "qty": 100,
      "unit": "meter",
      "unit_price": 12500,
      "line_total": 1250000
    }
  ],
  "subtotal": 1250000,
  "tax_rate": 0.11,
  "tax_amount": 137500,
  "shipping": 0,
  "discount": 0,
  "total_amount": 1387500,
  "currency": "IDR",
  "payment_terms": "30 hari setelah invoice",
  "delivery_date": null,
  "notes": null,
  "confidence": {
    "po_number": 0.95,
    "po_date": 0.9,
    "supplier.name": 0.88,
    "supplier.npwp": 0.7,
    "subtotal": 0.93,
    "total_amount": 0.93
  }
}
```

### Aturan penulisan prompt (supaya konsisten & bisa dipertanggungjawabkan)

1. **Angka**: keluarkan sebagai integer rupiah **tanpa** titik/koma/`Rp`
   (`"total_amount": 1387500`). Normalisasi teks "1.387.500,00" → `1387500` dikerjakan di kode.
2. **Tanggal**: ISO-8601 `YYYY-MM-DD` (tanggal Indonesia "20/11/2026" → `2026-11-20`).
3. **Tidak ada data → `null`**, dilarang menebak. Ini poin anti-halusinasi.
4. **Jangan menghitung** total; ambil apa yang tertulis. Perhitungan adalah tugas *validator*,
   sehingga selisih antara hitungan sistem dan angka dokumen menjadi sinyal kualitas.
5. `confidence` **tidak** diminta dari LLM (LLM tidak kalibrasi diri dengan baik).
   Confidence dihitung oleh sistem (lihat §4).
6. Output **hanya JSON**, tanpa penjelasan, tanpa markdown fence.

## 3. Normalisasi (di `po-core`)

| Kasus | Masukan | Keluaran | Catatan |
|---|---|---|---|
| Angka ribuan Indonesia | `1.250.000,00` | `1250000` | titik = ribuan, koma = desimal |
| Angka format Inggris | `1,250,000.00` | `1250000` | deteksi dari pola koma/titik |
| Prefix mata uang | `Rp 1.250.000,-` | `1250000` | strip/trailing `,-` dibuang |
| Qty dengan satuan menempel | `100 m` / `100mtr` | `100` + unit `meter` | tabel alias satuan |
| Tanggal | `20/11/2026`, `20 November 2026` | `2026-11-20` | parser Indonesia (bulan: Januari…Desember) |
| NPWP | `012345678012000` | `01.234.567.8-012.000` | 15 digit, format baku |
| Nomor PO | `po 2026/00123` | `PO/2026/00123` | uppercase + separator seragam |
| Spasi ganda / karakter aneh | `PT  Sinar “Abadi”` | `PT Sinar "Abadi"` | pembersihan OCR artifact |

## 4. Aturan Validasi (V1–V7) & Confidence

| Kode | Aturan | Bobot | Jika gagal |
|---|---|---|---|
| V1 | `po_number` cocok pola `^[A-Z]{2,4}[/-]\d{4}[/-]\d{3,6}$` | kritis | status `needs_review`, flag merah |
| V2 | `po_date` valid & tidak di masa depan > 1 hari; ≤ 10 tahun ke belakang | tinggi | kuning |
| V3 | NPWP vendor = 15 digit setelah normalisasi | sedang | kuning |
| V4 | Setiap `qty > 0`, `unit_price ≥ 0`, `\|qty*unit_price − line_total\| ≤ 1` | tinggi | merah per item |
| V5 | `\|Σ line_total − subtotal\| ≤ max(1, 0.01×subtotal)` | kritis | merah |
| V6 | `tax_amount ≈ tax_rate × DPP` (toleransi Rp 1) | tinggi | kuning |
| V7 | `total_amount ≈ subtotal + tax + shipping − discount` (toleransi Rp 1) | kritis | merah |
| V8 | Tidak ada duplikat `po_number` di DB (kecuali dokumen yang sama) | kritis | blokir simpan |

Prioritas **tidak** divalidasi sebagai V-rule: salah menandai "mendesak" tidak membuat
dokumennya salah secara aritmatika, dan memaksa `needs_review` untuk setiap label yang
meragukan akan menenggelamkan antrean. Yang dilakukan sistem adalah mencatat konflik
(LLM vs label di dokumen) dan menyimpan asalnya, lalu E7 mengukur seberapa sering
keputusan itu benar.

**Confidence per field** (bukan dari LLM):

```
skor = 0.40 × c_ocr      (rata-rata word confidence Tesseract pada area nilai)
     + 0.30 × c_valid    (1.0 lolos aturan terkait, 0.5 sebagian, 0.0 gagal)
     + 0.20 × c_format   (1.0 pola baku, 0.5 perlu normalisasi berat, 0.0 tak dikenali)
     + 0.10 × c_agree    (1.0 jika LLM & regex/heuristik independen sepakat, 0.5 ragu)
```

Keputusan:
- `≥ 0.85` → **auto-accept** (hijau)
- `0.60 – 0.85` → **review** (kuning)
- `< 0.60` atau aturan kritis gagal → **reject/red** (wajib koreksi)

Bobot di atas adalah **hipotesis awal** — kalibrasi ulang di BAB 5 memakai data ground truth
(tunjukkan tabel kalibrasi sebelum/sesudah; ini nilai tambah akademis).

### Catatan PPN Indonesia (untuk V6)

Per 2025–2026, tarif PPN nominal **12%** dikenakan atas DPP nilai lain **11/12** untuk barang/jasa
non-mewah → **beban efektif 11%**. Karena itu:

- `tax_rate` disimpan sebagai **tarif efektif** (0.11) *atau* pasangan `(0.12, DPP 11/12)`.
- Pada dokumen nyata, yang tertulis biasanya angka rupiah — **ikuti dokumen**, jangan "membetulkan".
  Validator hanya memberi peringatan jika selisih > Rp 1 dengan kedua interpretasi.
- Dokumentasikan di BAB 3 bahwa sistem menangani dua konvensi ini (bukti pemahaman domain,
  sering jadi pertanyaan penguji).

Referensi: PMK 131/2024, UU 7/2021 (HPP).

## 5. Master Data Supplier — pencocokan

Saat PO diekstrak, `supplier.name` harus dipetakan ke `suppliers.id`:

1. Normalisasi nama (`PT`, `CV`, `Tbk`, tanda baca, spasi) → kunci pembanding.
2. Cocokkan NPWP lebih dulu (paling kuat).
3. Jika NPWP kosong → **fuzzy match** (Levenshtein / trigram, ambang 0.85) →
   jika ≥ 0.85 pilih kandidat terbaik, jika 0.70–0.85 tampilkan "mungkin ini?" ke operator,
   jika < 0.70 buat supplier baru (status `unverified`).
4. Jangan pernah *auto-merge* dua supplier tanpa konfirmasi manusia → risiko salah gabung data keuangan.
