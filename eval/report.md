# Laporan Evaluasi Ekstraksi PO

- Provider: `mock`
- Prompt: `v2`
- Dataset: `data/synthetic/documents`
- Dokumen: 54
- Toleransi nominal: Rp 1
- Tanggal acuan V2: 2026-12-02
- Validasi V1–V8: **aktif**

## Ringkasan

| Metrik | Nilai |
|---|---|
| Mikro F1 | 0.948 |
| Makro F1 | 0.970 |
| Dokumen tepat 100% | 59.3% (32/54) |
| Presisi auto-accept | 100.0% (32/32 dokumen) |

## Metrik per Field

| Field | N | TP | FP | FN | TN | Precision | Recall | F1 |
|---|---|---|---|---|---|---|---|---|
| `items[].line_total` | 264 | 231 | 0 | 33 | 0 | 1.000 | 0.875 | 0.933 |
| `items[].unit_price` | 264 | 231 | 0 | 33 | 0 | 1.000 | 0.875 | 0.933 |
| `po_date` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `po_number` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `subtotal` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `supplier.name` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `total_amount` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `discount` | 7 | 7 | 0 | 0 | 47 | 1.000 | 1.000 | 1.000 |
| `items.count` | 43 | 43 | 11 | 0 | 0 | 0.796 | 1.000 | 0.887 |
| `items[].description` | 264 | 231 | 0 | 33 | 0 | 1.000 | 0.875 | 0.933 |
| `items[].qty` | 264 | 231 | 0 | 33 | 0 | 1.000 | 0.875 | 0.933 |
| `items[].unit` | 264 | 231 | 0 | 33 | 0 | 1.000 | 0.875 | 0.933 |
| `shipping` | 10 | 10 | 0 | 0 | 44 | 1.000 | 1.000 | 1.000 |
| `supplier.npwp` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `tax_amount` | 54 | 54 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |

## Kualitas Teks Masukan (E1)

| Metrik | Nilai |
|---|---|
| CER rata-rata | 0.000 |
| WER rata-rata | 0.000 |
| Sampel | 54 dokumen |

Asal teks masukan:

- `synthetic`: 54 dokumen

CER/WER dihitung terhadap teks sintetis dari ground truth. Teks itu adalah
satu-satunya transkripsi ideal yang tersedia, sehingga angka ini mengukur
**kesetiaan OCR**, bukan kesetiaan LLM. Untuk `asal = text-layer` nilainya
mendekati 0 karena PDF digital memang tidak perlu OCR — jangan dilaporkan
sebagai bukti kualitas Tesseract.

## Khasiat Validasi (E5)

| Metrik | Nilai |
|---|---|
| Temuan kritis (validasi penuh) | 22 pada 22 dokumen |
| Temuan kritis yang lolos | 0 pada 0 dokumen |
| Temuan kritis tertahan | 100.0% |


## Distribusi Keputusan Sistem

| Keputusan | Jumlah |
|---|---|
| otomatis | 32 |
| wajib dikoreksi | 22 |

## Catatan Metodologi

- Nilai dibandingkan **setelah normalisasi** (rupiah integer, tanggal ISO, satuan kanonik).
- `items[].*` adalah hasil generalisasi jalur field: `items[3].unit_price` → `items[].unit_price`
  agar tabel terbaca dan tidak bergantung pada nomor baris.
- TN (kedua sisi kosong) dilaporkan terpisah; metrik tidak bisa dinaikkan dengan
  menjawab `null` untuk semuanya karena recall akan jatuh.
- **Presisi auto-accept** adalah metrik paling praktis: dari field yang sistem terima
  tanpa review, berapa yang benar. Ini inti eksperimen E6 (kalibrasi bobot confidence).
- Mode `mock` adalah **baseline heuristik**, bukan model bahasa. Selisihnya terhadap
  provider sungguhan menunjukkan kontribusi LLM — argumen yang kuat di BAB 5.
