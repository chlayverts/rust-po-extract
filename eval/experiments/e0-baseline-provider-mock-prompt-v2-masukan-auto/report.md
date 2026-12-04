# Percobaan E0 — baseline provider=mock, prompt=v2, masukan=auto

Dijalankan: 2026-12-04T15:06:37.227017652+00:00 → 2026-12-04T15:06:37.639396208+00:00

Dataset: `data/synthetic/documents` (54 dokumen)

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
- ⚠ Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.

## Hasil

| Percobaan | Dokumen | Dokumen tepat | F1 mikro | Presisi auto-accept | Asal teks | CER | WER | Kritis tertahan | Token | ms/dok |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| baseline provider=mock, prompt=v2, masukan=auto | 54 | 0.0% | 0.917 | 1.000 | synthetic (54) | 0.000 | 0.000 | 100% (30/30) | 5992 | 0 |

## Tafsir wajib

- Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.
- Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.
