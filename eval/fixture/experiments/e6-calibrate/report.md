# Percobaan E6 — kalibrasi provider=mock, model=heuristic-v1, masukan=auto

Dijalankan: 2026-12-05T02:58:29.025345324+00:00 → 2026-12-05T02:58:29.025412656+00:00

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
- ⚠ Mode fixture: ground truth dirusak (drop_field 10%, digit_flip 10%).
- ⚠ Daya pisah: skor 0.737–0.870 (lebar 0.133), 51 nilai berbeda dari 200 dokumen.

## Hasil — sapuan ambang

Provider `mock`, model `heuristic-v1`, 200 dokumen, teks masukan `auto`.


> bab5-ringkas: Sapuan ambang: ambang 0.85 → 96/200 dokumen auto-accept, presisi 52.1%
> skor-dokumen: terendah 0.737, maksimum 0.870, 200 dari 200 di bawah 1,000
| Ambang | Auto-accept | Presisi | Salah terima | Ditolak validasi | Review |
|---:|---:|---:|---:|---:|---:|
| 0.70 | 110 | 45.5% | 60 | 90 | 0 |
| 0.75 | 110 | 45.5% | 60 | 90 | 0 |
| 0.80 | 110 | 45.5% | 60 | 90 | 0 |
| 0.85 | 96 | 52.1% | 46 | 90 | 14 |
| 0.90 | 0 | 0.0% | 0 | 90 | 110 |
| 0.95 | 0 | 0.0% | 0 | 90 | 110 |

Dokumen yang ditolak validasi (temuan kritis) tidak pernah masuk hitungan 
auto-accept, berapa pun ambangnya: 90 dari 200 dokumen.

> **Peringatan daya pisah.** Skor dokumen hanya mencakup 0.737–0.870 (lebar 0.133), dengan 51 nilai berbeda 
> dari 200 dokumen. 1 dari 6 ambang yang disapu berada **di bawah skor terendah**, 
> sehingga barisnya identik bukan karena kalibrasi berhasil, melainkan karena ambang 
> itu tidak pernah membelah data.
> 
> Percobaan ini **sudah** memakai `--fixture`; skor yang tetap bertumpuk berarti 
> perusakan tidak sampai ke jalur penilaian (skor dihitung dari temuan validasi atas 
> hasil ekstraksi), bukan berarti datanya terlalu bersih.

Kolom **Ditolak validasi** berisi dokumen yang punya temuan kritis, sehingga
pipeline menolaknya sebelum sempat auto-accept (90 dokumen pada
percobaan ini). Dokumen itu tidak masuk hitungan presisi: presisinya adalah
presisi *di antara yang benar-benar lolos*, bukan di antara seluruh dokumen.

## Cara memilih ambang

Kriteria dipilih **sebelum** melihat hasil, mis. "presisi ≥ 98% dengan auto-accept maksimum". Ambang dengan presisi 100% tetapi auto-accept hanya 1 dokumen berarti sistem menyerahkan hampir seluruh pekerjaan kepada manusia — aman, tetapi tidak menjawab tujuan penelitian. Kolom "Salah terima" adalah risiko yang harus dilaporkan apa adanya.
