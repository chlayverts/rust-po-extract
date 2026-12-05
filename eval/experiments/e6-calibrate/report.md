# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-05T02:33:54.382506238+00:00 → 2026-12-05T02:33:54.382547806+00:00

Dataset: `data/synthetic/documents` (200 dokumen)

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

Provider `mock`, model `heuristic-v1`, 200 dokumen, teks masukan `auto`.


> bab5-ringkas: Sapuan ambang: ambang 0.70 → 200/200 dokumen auto-accept, presisi 100.0%
> skor-dokumen: terendah 0.866, maksimum 0.870, 200 dari 200 di bawah 1,000
| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |
|---:|---:|---:|---:|---:|---:|
| 0.70 | 200 | 100.0% | 0 | 0 | 0 |
| 0.75 | 200 | 100.0% | 0 | 0 | 0 |
| 0.80 | 200 | 100.0% | 0 | 0 | 0 |
| 0.85 | 200 | 100.0% | 0 | 0 | 0 |
| 0.90 | 0 | 0.0% | 0 | 0 | 200 |
| 0.95 | 0 | 0.0% | 0 | 0 | 200 |

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
