# Pratinjau Evaluasi (mirror Python)

> **Bukan hasil resmi.** Angka ini dihasilkan `tools/eval/preview.py` — mirror Python
> dari baseline heuristik & metrik Rust — karena sandbox pengembangan tidak memiliki
> toolchain Rust. Hasil resmi BAB 5 diambil dari `cargo run -p eval`.

- Dokumen dievaluasi: **24** (yang teksnya terbaca tanpa OCR)
- Dilewati (butuh OCR): **30**
- Toleransi nominal: Rp 1e+00
- Pembanding: **baseline heuristik** (bukan LLM)

## Metrik per Field

| Field | N | TP | FP | FN | TN | Precision | Recall | F1 |
|---|---|---|---|---|---|---|---|---|
| `po_date` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `po_number` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `subtotal` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `total_amount` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items.count` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].description` | 117 | 117 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].line_total` | 117 | 117 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].qty` | 117 | 117 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].unit` | 117 | 117 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `items[].unit_price` | 117 | 117 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `supplier.name` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `supplier.npwp` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |
| `tax_amount` | 24 | 24 | 0 | 0 | 0 | 1.000 | 1.000 | 1.000 |

**Mikro F1 = 1.000** (precision 1.000, recall 1.000)

## Cara membaca angka ini (dan mengapa F1 = 1,000 bukan kabar baik)

Pada PDF digital yang bersih, baseline heuristik mencapai F1 hampir sempurna. Itu
**wajar dan bukan bukti sistem hebat**: teks PDF sudah tersusun secara linear, sehingga
membacanya kembali hanyalah pekerjaan pola tata letak, bukan penalaran. Yang penting
dari hasil ini:

1. **Pipeline-nya benar.** Normalisasi (rupiah, tanggal, satuan), aturan V1–V8, dan
   perhitungan metrik bekerja pada data nyata tanpa error.
2. **Bottleneck-nya bukan di LLM, melainkan di OCR.** Dokumen scan/foto (30 dari 54)
   tidak dapat diukur di sini karena membutuhkan Tesseract. Di sanalah kesulitan
   sesungguhnya berada (`docs/06` §4: E-OCR dan E-SEG).
3. **Baseline wajib dilaporkan.** Tanpa angka ini, klaim "LLM meningkatkan akurasi"
   tidak dapat dibuktikan. Rencana BAB 5: bandingkan baseline, Tesseract+LLM, dan
   LLM multimodal pada kategori scan/foto yang sama.

### Bug yang tertangkap pratinjau ini

Tiga bug nyata ditemukan dan diperbaiki sebelum kode Rust pernah dikompilasi:

| Bug | Gejala | Perbaikan |
|---|---|---|
| Label `total` cocok dengan `Subtotal` | `total_amount` terisi nilai subtotal | cocok persis didahulukan, lalu awalan |
| Persentase dibaca sebagai nominal | `PPN 11% 249.700` → 11 | token ber-`%` dilewati |
| Tukar hari/bulan pada tanggal numerik | `18/09/2026` gagal | coba DD/MM → YYYY/MM/DD → MM/DD, validasi dengan kalender |

Karena itu pratinjau ini dipertahankan di repo sebagai bukti proses (bahan BAB 4),
bukan sebagai hasil akhir.

