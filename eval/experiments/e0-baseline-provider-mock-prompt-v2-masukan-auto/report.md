# Percobaan E0 — baseline provider=mock, prompt=v2, masukan=auto

Dijalankan: 2026-12-05T02:21:25.276969896+00:00 → 2026-12-05T02:21:26.879922230+00:00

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
- ⚠ Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.

## Hasil

| Percobaan | Dokumen | Dokumen tepat | F1 mikro | Presisi auto-accept | Asal teks | CER | WER | Kritis tertahan | Token | ms/dok |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| baseline provider=mock, prompt=v2, masukan=auto | 200 | 67.5% | 0.962 | 1.000 | synthetic (200) | 0.000 | 0.000 | 100% (69/69) | 22246 | 1 |

## Tafsir wajib

- Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.
- Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.
