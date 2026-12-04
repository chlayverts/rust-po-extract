# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-04T15:49:17.593123991+00:00 → 2026-12-04T15:49:17.593172792+00:00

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


> bab5-ringkas: Sapuan ambang: ambang 0.70 → 28/54 dokumen auto-accept, presisi 100.0%
| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |
|---:|---:|---:|---:|---:|---:|
| 0.70 | 28 | 100.0% | 0 | 26 | 0 |
| 0.75 | 28 | 100.0% | 0 | 26 | 0 |
| 0.80 | 28 | 100.0% | 0 | 26 | 0 |
| 0.85 | 28 | 100.0% | 0 | 26 | 0 |
| 0.90 | 0 | 0.0% | 0 | 26 | 28 |
| 0.95 | 0 | 0.0% | 0 | 26 | 28 |

Dokumen yang ditolak validasi (temuan kritis) tidak pernah masuk hitungan 
auto-accept, berapa pun ambangnya: 26 dari 54 dokumen.

Kolom **Ditolak validasi** berisi dokumen yang punya temuan kritis, sehingga
pipeline menolaknya sebelum sempat auto-accept (26 dokumen pada
percobaan ini). Dokumen itu tidak masuk hitungan presisi: presisinya adalah
presisi *di antara yang benar-benar lolos*, bukan di antara seluruh dokumen.

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
