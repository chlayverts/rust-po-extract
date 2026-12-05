# Laporan Evaluasi Ekstraksi PO

- Provider: `mock`
- Prompt: `v2`
- Dataset: `data/synthetic/documents`
- Dokumen: 200
- Toleransi nominal: Rp 1
- Tanggal acuan V2: 2026-12-02
- Validasi V1–V8: **aktif**

## Ringkasan

| Metrik | Nilai |
|---|---|
| Mikro F1 | 1.000 |
| Makro F1 | 1.000 |
| Dokumen tepat 100% | 100.0% (200/200) |
| Presisi auto-accept | 100.0% (200/200 dokumen) |
| Skor dokumen (min – maks) | 0.866 – 0.870 |
| Dokumen dengan skor < 1,0 | 200 dari 200 |

## Metrik per Field

| Field | N | TP | FP | FN | TN | Precision | Recall | F1 |
|---|---|---|---|---|---|---|---|---|
| `items[].line_total` | 918 | 918 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].unit_price` | 918 | 918 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `po_date` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `po_number` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `subtotal` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `supplier.name` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `total_amount` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `discount` | 28 | 28 | 0 | 0 | 172 | 1.000 | 1.000 | 1.000 |
| `items.count` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].description` | 918 | 918 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].qty` | 918 | 918 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].unit` | 918 | 918 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `shipping` | 40 | 40 | 0 | 0 | 160 | 1.000 | 1.000 | 1.000 |
| `supplier.npwp` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `tax_amount` | 200 | 200 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |

## Kualitas Teks Masukan (E1)

| Metrik | Nilai |
|---|---|
| CER rata-rata | 0.000 |
| WER rata-rata | 0.000 |
| Sampel | 200 dokumen |

Asal teks masukan:

- `synthetic`: 200 dokumen

CER/WER dihitung terhadap teks sintetis dari ground truth. Teks itu adalah
satu-satunya transkripsi ideal yang tersedia, sehingga angka ini mengukur
**kesetiaan OCR**, bukan kesetiaan LLM. Untuk `asal = text-layer` nilainya
mendekati 0 karena PDF digital memang tidak perlu OCR — jangan dilaporkan
sebagai bukti kualitas Tesseract.

## Khasiat Validasi (E5)

| Metrik | Nilai |
|---|---|
| Temuan kritis (validasi penuh) | 0 pada 0 dokumen |
| Temuan kritis yang lolos | 0 pada 0 dokumen |
| Temuan kritis tertahan | — (tidak ada temuan kritis pada percobaan ini) |


## Distribusi Keputusan Sistem

| Keputusan | Jumlah |
|---|---|
| otomatis | 200 |

## Deteksi Prioritas Mendesak (E7)

| Metrik | Nilai |
|---|---|
| Recall dokumen mendesak | 100.0% (50/50) |
| Presisi | 100.0% |
| Akurasi biner | 100.0% |
| Dokumen normal (ground truth) | 150 |
| Salah sebut mendesak (alarm palsu) | 0 |
| Label LLM sepakat dengan dokumen | 50 dokumen |
| Konflik LLM vs dokumen | 0 dokumen |

Keputusan prioritas memakai **dua** sumber: label `priority` dari JSON model dan
label yang benar-benar tercetak di teks masukan (banner SEGERA / baris Prioritas).
Dokumen yang tidak memuat penanda dianggap normal, dan sistem **tidak** menyimpulkan
prioritas dari besarnya nominal atau dekatnya tanggal pengiriman. Karena dataset
sintetis menuliskan label itu ke berkas, angka di atas adalah batas atas: pada
dokumen nyata, label bisa hilang karena OCR — dan itulah yang diukur E1.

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
