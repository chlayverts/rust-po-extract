# Bahan BAB 4–5 (dibangkitkan otomatis)

> Berkas ini **dibangkitkan** oleh `tools/bab5/susun.py` dari keluaran biner
> `eval`. Jangan sunting manual: sunting percobaannya, lalu jalankan ulang
> `make bab5`. Setiap tabel mencantumkan berkas asalnya.

Angka pada dokumen ini berasal dari `metrics.csv` dan `manifest.json`; tidak ada
nilai yang diketik tangan.

## Angka kunci

- Mikro F1 keluaran `eval run`: **0.917**
- Field diukur: **15**
- Dokumen: **54**
- Percobaan: `E0` — baseline provider=mock, prompt=v2, masukan=auto

## Metrik per field (keluaran eval run)

Sumber: `eval/metrics.csv`

| Field | N | TP | FP | FN | Precision | Recall | F1 | Keyakinan |
|---|---|---|---|---|---|---|---|---|
| `po_number` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `po_date` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `supplier.name` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `supplier.npwp` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `subtotal` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `tax_amount` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `total_amount` | 54 | 54 | 0 | 0 | 1.000 | 1.000 | 1.000 | — |
| `items.count` | 43 | 43 | 11 | 0 | 0.796 | 1.000 | 0.887 | — |
| `items[].description` | 264 | 231 | 0 | 33 | 1.000 | 0.875 | 0.933 | — |
| `items[].qty` | 264 | 231 | 0 | 33 | 1.000 | 0.875 | 0.933 | — |
| `items[].unit` | 264 | 231 | 0 | 33 | 1.000 | 0.875 | 0.933 | — |
| `items[].unit_price` | 264 | 231 | 0 | 33 | 1.000 | 0.875 | 0.933 | — |
| `items[].line_total` | 264 | 231 | 0 | 33 | 1.000 | 0.875 | 0.933 | — |
| `discount` | 54 | 0 | 0 | 54 | 0.000 | 0.000 | 0.000 | — |
| `shipping` | 54 | 0 | 0 | 54 | 0.000 | 0.000 | 0.000 | — |

**Mikro F1 = 0.917** (TP 1576, FP 11, FN 273)


> **Sebagai pembanding, bukan hasil:** mirror Python di `eval/report_preview.md`
> mengukur 24 PDF digital saja (mikro F1 1.000).
> Angka itu **tidak** boleh dikutip sebagai hasil; ia hanya menunjukkan
> bahwa dokumen digital yang rapi mudah dibaca. Kesulitan
> sesungguhnya ada pada dokumen scan/foto yang membutuhkan OCR — diukur di E1.

## Definisi metrik yang dipakai

| Istilah | Arti di penelitian ini |
|---|---|
| TP | nilai sistem sama dengan ground truth (nominal: selisih ≤ toleransi) |
| FP | sistem mengisi nilai, ground truth kosong **atau** nilainya berbeda |
| FN | ground truth berisi, sistem mengosongkan |
| TN | keduanya kosong (field opsional yang memang tidak ada di dokumen) |
| Precision | TP / (TP + FP) |
| Recall | TP / (TP + FN) |
| F1 | rata-rata harmonik precision & recall |
| Mikro F1 | dihitung dari total TP/FP/FN seluruh field — field dengan banyak contoh (item) berbobot lebih besar |

Jumlah contoh pada laporan ini: **529** untuk field tingkat dokumen dan **1320** untuk field tingkat item. Toleransi nominal: —.

> **Mengapa mikro, bukan makro saja.** Field item punya ratusan contoh sedangkan
> field dokumen hanya puluhan. Rerata biasa (makro) akan memberi bobot sama pada
> `notes` dan `items[].line_total`, sehingga angka terlihat lebih baik daripada
> kenyataan. Keduanya dilaporkan; kesimpulan memakai mikro.

## Rekap percobaan

| Kode | Konfigurasi | Dokumen | Mikro F1 | Dokumen tepat | Auto-accept benar | Peringatan |
|---|---|---|---|---|---|---|
| `E0` | provider `mock`, prompt `v2`, OCR `auto`, model `heuristic-v1` | 54 | 0.917 | 0.0% | 28/28 benar | Tesseract tidak terdeteksi: dokumen scan/foto tidak dapat diproses. Hasil hanya mencerminkan PDF digital.; Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5. (+1) |
| `E6` | Sapuan ambang: ambang 0.70 → 28/54 dokumen auto-accept, presisi 100.0% | 54 | — | — | — | Angka kalibrasi ada di report.md; manifest ini hanya merekam konfigurasi. |

Setiap baris dapat dibuka ulang:
- `E0` → `eval/experiments/e0-baseline-provider-mock-prompt-v2-masukan-auto/`
- `E6` → `eval/experiments/e6-calibrate/`

## Kondisi lingkungan saat percobaan

| Aspek | Nilai | Arti bagi pembaca |
|---|---|---|
| OS | `linux` | lingkungan uji, bukan lingkungan produksi |
| Tesseract | **tidak tersedia** | hasil E1 tidak dapat diukur di mesin ini; butuh Tesseract |
| Poppler | tersedia | PDF text layer & rasterisasi tersedia |
| Versi aplikasi | `0.1.0` | — |
| Versi prompt | `v2` | template yang benar-benar dimuat |

**Peringatan yang tercatat pada manifest** (harus disebut di BAB 5):
- Tesseract tidak terdeteksi: dokumen scan/foto tidak dapat diproses. Hasil hanya mencerminkan PDF digital.
- Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.
- Ada percobaan yang memakai teks **sintetis** dari ground truth. F1-nya adalah batas atas kualitas LLM, **bukan** akurasi sistem pada dokumen nyata — angka ini tidak boleh dipakai menjawab pertanyaan tentang kualitas OCR.

## Keterbatasan yang harus dinyatakan

Peringatan berikut berasal langsung dari manifest percobaan:

- Sebagian/semua baris memakai provider `mock` atau mode `fixture`. Angka ini adalah baseline pembanding, bukan hasil LLM sungguhan. Wajib dilabeli demikian di tabel BAB 5.

Selain itu, batas berikut berlaku terlepas dari hasil angka:

1. **Dataset sintetis.** Dokumen dibuat oleh skrip sendiri, sehingga ground truth
   bebas kesalahan anotasi — tetapi juga bebas dari keanehan dokumen nyata
   (stempel miring, tulisan tangan, tabel tidak beraturan).
2. **OCR bergantung pada Tesseract.** Kualitasnya pada tabel PO berbeda jauh antar
   mesin; angka E1 hanya berlaku untuk versi & parameter yang dicatat di manifest.
3. **LLM dapat berhalusinasi.** Validasi V1–V8 menangkap sebagian (aritmatika,
   tanggal, duplikat), bukan semua. Karena itu tidak ada jalur yang langsung
   `approved` tanpa manusia.
4. **Uji pengguna kecil (D4).** Jumlah responden terbatas; hasil SUS bersifat
   indikatif, bukan generalisasi populasi.
5. **Satu pengguna konkuren.** Server demo berjalan di satu mesin; belum diuji
   dengan banyak pengguna serentak.

---

## Memperbarui angka ini

Dokumen ini dibangkitkan ulang dari `eval/` setiap kali `make bab5` dijalankan;
jangan sunting tabelnya dengan tangan karena akan tertimpa.

- Angka resmi: `cargo run -p eval -- run --provider mock --out eval` (atau
  provider sungguhan dengan API key).
- Bila Tesseract tersedia, jalankan E1 (`make eval-ocr`) agar CER/WER terukur dan
  dokumen scan/foto ikut dinilai.
- Gambar: `make bab5-gambar` (membaca `eval/metrics.csv` dan `eval/d4/sus.csv`).

---

## Percobaan yang belum dijalankan

Tabel di atas hanya berisi percobaan yang manifest-nya ada di `eval/experiments/`.
Yang sudah ada pada dokumen ini: `E0`, `E6`. Sisanya masih kosong — dan
sebagian pertanyaan skripsi hanya bisa dijawab oleh percobaan itu, bukan
oleh angka E0.

Yang bisa dijalankan **sekarang** (tanpa API key):

```bash
make eval-mock        # E0 baseline, provider mock
make eval-validate    # E5 validasi aktif vs dimatikan
make eval-robust      # E6b ketahanan berkas
make bab5             # bangkitkan ulang dokumen ini
```

Yang butuh API key (E2, E3, E4b) dan Tesseract (E1) dijalankan di laptop:

```bash
make eval-prompt eval-model eval-input eval-ocr
make bab5
```

Panduan menulis subbab per subbab: [`docs/11-bahan-bab4-bab5.md`](../11-bahan-bab4-bab5.md).
