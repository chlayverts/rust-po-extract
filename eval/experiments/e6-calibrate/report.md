# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-05T02:52:37.236799028+00:00 → 2026-12-05T02:52:37.236869545+00:00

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
- ⚠ Daya pisah: skor 0.866–0.870 (lebar 0.004), 4 nilai berbeda dari 200 dokumen.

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

> **Peringatan daya pisah.** Skor dokumen hanya mencakup 0.866–0.870 (lebar 0.004), dengan 4 nilai berbeda 
> dari 200 dokumen. 4 dari 6 ambang yang disapu berada **di bawah skor terendah**, 
> sehingga barisnya identik bukan karena kalibrasi berhasil, melainkan karena ambang 
> itu tidak pernah membelah data.
> 
> Untuk ambang yang bermakna, percobaan harus memuat dokumen dengan skor rendah 
> (mis. lewat `--fixture` yang merusak hasil, atau OCR sungguhan pada kategori 
> scan/foto) sehingga ada dokumen di kedua sisi ambang.

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
