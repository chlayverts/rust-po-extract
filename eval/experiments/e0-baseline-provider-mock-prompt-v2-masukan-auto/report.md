# Percobaan E0 — baseline provider=mock, prompt=v2, masukan=auto

Dijalankan: 2026-12-05T02:42:13.877781562+00:00 → 2026-12-05T02:42:15.855353211+00:00

Dataset: `data/synthetic/documents` (200 dokumen)

## Konfigurasi

| Parameter | Nilai |
|---|---|
| Provider | `mock` |
| Model | `heuristic-v1` |
| Prompt | `v2` |
| OCR | `auto` |
| Mode | `real` |

## Lingkungan

- OS: `linux`
- Tesseract: **tidak tersedia**
- Poppler: tersedia

## Peringatan

- ⚠ Tesseract tidak terdeteksi: dokumen scan/foto tidak dapat diproses. Hasil hanya mencerminkan PDF digital.
- ⚠ Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.
- ⚠ Ada percobaan dengan F1 = 1.000. Periksa apakah dataset yang dievaluasi hanya PDF digital (teks lapisan digital, tanpa OCR): bila ya, angka ini mengukur kemampuan parser, bukan ketahanan OCR.
- ⚠ Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.

## Hasil

| Percobaan | Dokumen | Dokumen tepat | F1 mikro | Presisi auto-accept | Asal teks | CER | WER | Token | ms/dok | Recall mendesak | Presisi mendesak |
|---|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|
| baseline provider=mock, prompt=v2, masukan=auto | 200 | 100.0% | 1.000 | 1.000 | synthetic (200) | 0.000 | 0.000 | 22246 | 1 | 100.0% | 100.0% |

## Tafsir wajib

- Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.
- Ada percobaan dengan F1 = 1.000. Periksa apakah dataset yang dievaluasi hanya PDF digital (teks lapisan digital, tanpa OCR): bila ya, angka ini mengukur kemampuan parser, bukan ketahanan OCR.
- Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.
