# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-05T02:52:37.580267486+00:00 → 2026-12-05T02:52:37.580322369+00:00

Dataset: `data/synthetic/documents` (0 dokumen)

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
- ⚠ Mode fixture: ground truth dirusak (drop_field 10%, digit_flip 10%).

## Hasil — sapuan ambang

Provider `mock`, model `heuristic-v1`, 0 dokumen, teks masukan `auto`.


> bab5-ringkas: Sapuan ambang: 6 nilai diuji
| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |
|---:|---:|---:|---:|---:|---:|
| 0.70 | 0 | 0.0% | 0 | 0 | 0 |
| 0.75 | 0 | 0.0% | 0 | 0 | 0 |
| 0.80 | 0 | 0.0% | 0 | 0 | 0 |
| 0.85 | 0 | 0.0% | 0 | 0 | 0 |
| 0.90 | 0 | 0.0% | 0 | 0 | 0 |
| 0.95 | 0 | 0.0% | 0 | 0 | 0 |

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
