# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-04T15:36:13.929627773+00:00 → 2026-12-04T15:36:13.929686140+00:00

Dataset: `data/synthetic/documents` (54 dokumen)

## Konfigurasi

| Parameter | Nilai |
|---|---|
| Provider | `mock` |
| Model | `heuristic-v1` |
| Prompt | `v2` |
| OCR | `auto` |
| Mode | `calibrate` |

## Lingkungan

- OS: `linux`
- Tesseract: **tidak tersedia**
- Poppler: tersedia

## Peringatan

- ⚠ Angka kalibrasi ada di report.md; manifest ini hanya merekam konfigurasi.

## Hasil — sapuan ambang

Provider `mock`, model `heuristic-v1`, 54 dokumen, teks masukan `auto`.


> bab5-ringkas: Sapuan ambang: ambang 0.85 → 45/54 dokumen auto-accept, presisi 68.9%
| Ambang | Auto-accept | Presisi | Salah terima | Review |
|---:|---:|---:|---:|---:|
| 0.70 | 54 | 59.3% | 22 | 0 |
| 0.75 | 54 | 59.3% | 22 | 0 |
| 0.80 | 54 | 59.3% | 22 | 0 |
| 0.85 | 45 | 68.9% | 14 | 9 |
| 0.90 | 0 | 0.0% | 0 | 54 |
| 0.95 | 0 | 0.0% | 0 | 54 |

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
