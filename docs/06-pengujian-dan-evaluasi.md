# 06 — Rencana Pengujian & Evaluasi Akurasi (BAB 5)

Bab 5 adalah tempat skripsi ini dinilai. Rencanakan sejak sekarang agar datanya bisa dikumpulkan
otomatis, bukan dihitung manual di akhir.

## 1. Dataset

| Kelompok | Jumlah | Keterangan |
|---|---|---|
| PO digital (PDF teks) | 15 | Kasus termudah — kontrol |
| PO scan bersih (300 DPI) | 15 | Kasus umum |
| PO foto HP (miring, bayangan) | 10 | Kasus sulit — uji ketahanan |
| PO rusak/aneh (buram, terpotong, kosong) | 5 | Uji *graceful failure* |
| **Total** | **45** | Dibagi 70% eksperimen / 30% uji akhir (hindari *overfit* prompt) |

Struktur folder:

```
data/ground_truth/PO-001/
├── source.pdf            # berkas asli (dianonimkan)
├── expected.json         # ground truth (format = RawExtraction ternormalisasi)
└── notes.md              # kondisi dokumen, kesulitan, catatan anotasi
```

Aturan anotasi: 2 orang mengisi 5 dokumen yang sama → hitung kesepakatan (inter-annotator);
catat di metodologi bahwa ground truth diverifikasi, bukan asal ketik satu orang.

> **Diperbarui 2026-12-10:** dua aturan itu kini punya alatnya.
> `make eval-siap` (`tools/eval/cek_ground_truth.py`) memeriksa berkas wajib, skema
> `RawExtraction`, uang harus **integer**, tanggal **ISO-8601**, tidak boleh ada `confidence`,
> `po_number` unik antar dokumen, serta kategori/anotator di `notes.md` — lalu melaporkan
> kesiapan E1–E4 (jumlah dokumen, pasangan anotasi, kunci API, dataset sintetis).
> `make eval-kesepakatan` menghitung **persentase kesepakatan dan Cohen's kappa** untuk pasangan
> `expected.json` + `expected.<inisial>.json`. Alasannya sederhana: "JSON valid" bukan jaminan
> jawabannya benar, dan ground truth yang salah akan tampil sebagai mesin yang buruk.

## 2. Eksperimen yang Harus Ada (agar BAB 5 kuat)

| No | Variabel yang diuji | Pembanding | Yang diukur |
|---|---|---|---|
| E1 | Kualitas OCR | Tesseract mentah vs Tesseract + preprocessing | CER, WER, word confidence |
| E2 | Prompt | v1 (minimal) vs v2 (few-shot + aturan format) | F1 per field |
| E3 | Model LLM | Model murah (mis. `gpt-4o-mini`) vs model lebih besar | F1, latency, token, biaya |
| E4 | Pendekatan | OCR→LLM teks vs LLM multimodal langsung | F1, biaya, waktu |
| E5 | Validasi | Tanpa validasi vs dengan validasi V1–V8 | % error aritmatika yang lolos ke DB (harus 0) |
| E6 | Confidence | Bobot awal vs bobot terkalibrasi | Akurasi klasifikasi auto-accept (berapa % auto-accept yang ternyata benar) |

E4 penting: penguji sering menanyakan "kenapa tidak langsung ke LLM multimodal?" —
punya datanya = jawaban yang tidak bisa dibantah.

**Status alat ukurnya** (lihat `docs/10` §1.2 untuk perintahnya):

| Kode | Alat yang mengukur | Catatan jujur |
|---|---|---|
| E1 | `eval compare --texts tesseract,tesseract-pre` | preprocessing = kontras + deskew ±5° + Otsu; bukan adaptif per blok |
| E2 | `eval compare --prompts` | hanya bermakna dengan provider sungguhan |
| E3 | `eval compare --models` | laporan menyertakan token, biaya perkiraan, latensi |
| E4 | `eval compare --texts` (sumber teks) & `--inputs teks,gambar` (multimodal) | jalur gambar belum diuji dengan API sungguhan |
| E5 | `eval compare --validate on,off` | yang diukur: temuan kritis yang **lolos**, bukan selisih F1 |
| E6 | `eval calibrate` | memakai fungsi skor yang sama dengan produksi (`po_core::confidence`) |

Dua kode tambahan yang **tidak** ada di tabel atas: `E0` (baseline internal biner `eval`,
pembanding, bukan pertanyaan penelitian) dan `E6b` (`eval robustness`, uji berkas buruk).
Keduanya harus disebut apa adanya di naskah agar penomoran tidak membingungkan penguji.

Untuk D4 (uji pengguna) alat ukurnya terpisah dari biner `eval`, karena datanya berasal
dari manusia: `make d4-sus` (skor SUS + CI 95%) dan `make d4-waktu` (manual vs sistem,
Wilcoxon berpasangan). Kolom "Percobaan" pada tabel `comparison.md` juga dapat dijadikan
grafik dengan `make d4-grafik` — grafik dibuat **dari** laporan Rust, bukan dihitung ulang,
supaya gambar dan tabel di naskah tidak mungkin berbeda.

### 2b. Dua pengukuran yang bukan akurasi

| Alat | Menjawab | Batas yang harus disebut di naskah |
|---|---|---|
| `make perf` (biner `perf` di `po-core`) | berapa lama bagian **milik kita**: deserialisasi JSON, normalisasi, validasi V1–V8, skoring — p50/p95/p99 | LLM, Tesseract, dan SQLite sengaja di luar lingkup; angkanya milik pihak ketiga |
| `make a11y` (`tools/demo/aksesibilitas.py`) | pelanggaran WCAG 2.0/2.1 A & AA yang **bisa dideteksi mesin** (axe-core): teks alternatif, label formulir, kontras, peran ARIA, bahasa halaman | bukan bukti "sudah aksesibel"; alur yang masuk akal dan urutan fokus nyata tetap butuh manusia |

Keduanya dijalankan pada setiap push (`kinerja p50/p95` dan `aksesibilitas (axe-core)` di CI),
sehingga angkanya punya tanggal dan commit — bukan hasil satu kali ukur yang tidak bisa diulang.

## 3. Metrik

Per field (bukan hanya per dokumen):

- **Exact match** — nilai ternormalisasi sama persis.
- **Precision / Recall / F1** — untuk field terstruktur (item, tanggal, nomor).
- **Toleransi angka** — nominal dianggap benar bila selisih ≤ Rp 1 (uji juga ≤ Rp 100 untuk lihat sensitivitas).
- **Field-level accuracy** — rata-rata tertimbang (field kritis ×3: `po_number`, `total_amount`, `po_date`, item `line_total`).
- **Document-level success** — dokumen dianggap sukses bila semua field kritis benar.
- **CER/WER** untuk kualitas OCR mentah.

Tabel yang harus muncul di BAB 5:

| Field | N | Exact | Prec | Rec | F1 | Rata confidence |
|---|---|---|---|---|---|---|
| po_number | 45 | … | … | … | … | … |
| po_date | 45 | … | … | … | … | … |
| supplier.name | 45 | … | … | … | … | … |
| supplier.npwp | 45 | … | … | … | … | … |
| items[].description | 132 | … | … | … | … | … |
| items[].qty | 132 | … | … | … | … | … |
| items[].unit_price | 132 | … | … | … | … | … |
| subtotal | 45 | … | … | … | … | … |
| tax_amount | 45 | … | … | … | … | … |
| total_amount | 45 | … | … | … | … | … |

## 4. Analisis Error (wajib — ini yang membedakan skripsi bagus dan biasa)

Klasifikasikan setiap kesalahan ke taksonomi:

| Kode | Jenis kesalahan | Contoh | Perbaikan yang diusulkan |
|---|---|---|---|
| E-OCR | karakter salah baca | `0` ↔ `O`, `1` ↔ `l`, `5` ↔ `S` | koreksi kontekstual, retry DPI lebih tinggi |
| E-SEG | salah segmentasi tabel | kolom harga masuk ke deskripsi | crop per kolom, prompt menandai batas kolom |
| E-MAP | field tertukar | NPWP pembeli terisi sebagai NPWP vendor | prompt diperjelas + cek silang posisi |
| E-AGG | angka agregat salah | total diambil dari baris terakhir tabel | instruksi "ambil dari label 'Total'" |
| E-HALL | halusinasi | LLM mengarang nomor PO | `null` wajib, temperature 0, validasi pola |
| E-UNIT | satuan hilang/salah | `100` tanpa `meter` | tabel alias satuan |

Sajikan **distribusi error per tipe** (tabel + grafik) dan jelaskan perbaikan yang berdampak.
Contoh narasi kuat: *"Setelah penambahan aturan pengambilan total, E-AGG turun dari 12 menjadi 2 kasus."*

## 5. Uji Pengguna (non-teknis)

- **SUS** (System Usability Scale, 10 pertanyaan, skala 1–5) → 5–10 responden (staf TU / mahasiswa
  yang pernah mengurus PO). Laporkan skor rata-rata + interpretasi (mis. 78 = "good").
- **Perbandingan waktu**: input 5 PO manual (stopwatch) vs 5 PO via sistem (termasuk waktu koreksi).
  Sajikan tabel rata-rata detik per PO + persentase penghematan.
- **Tingkat koreksi**: rata-rata jumlah field yang diubah operator per PO → indikator kualitas
  sekaligus bukti nilai *human-in-the-loop*.

**Alatnya sudah ada:** `tools/eval/d4_pengguna.py` (target `make d4-contoh`, `d4-sus`,
`d4-waktu`). Templat CSV, skor Brooke, uji Wilcoxon berpasangan, dan kuesioner SUS Bahasa
Indonesia siap cetak. Rincian rumus & batasnya: `docs/10` §3. Yang belum ada hanyalah
**data respondennya** — angka tidak dibuat-buat oleh skrip.

## 6. Uji Ketahanan (robustness)

| Skenario | Harapan |
|---|---|
| Berkas 12 MB | ditolak dengan pesan jelas (batas 10 MB) |
| PDF 20 halaman | diproses/dibatasi dengan pesan yang jelas |
| PDF terenkripsi password | error terkontrol, bukan panic |
| Gambar 0 byte / rusak | error terkontrol |
| Teks OCR < 40 karakter | job `failed` + saran "scan ulang dengan resolusi lebih tinggi" |
| API LLM mati/timeout | retry 2x, lalu status `needs_review` dengan pesan |
| Dua upload berkas sama (SHA-256 identik) | dideteksi, tawarkan "gunakan hasil ekstraksi sebelumnya" |
| Dua PO dengan nomor sama | V8 memblokir penyimpanan, minta konfirmasi |

## 7. Etika & Legalitas Data

- PO asli mengandung data komersial → **anonimkan** nama vendor, NPWP, dan nominal bila perlu.
- Cantumkan pernyataan: dataset dipakai hanya untuk penelitian, tidak dipublikasikan utuh.
- Jika memakai API LLM pihak ketiga, jelaskan di metodologi bahwa teks PO dikirim ke penyedia
  layanan → relevan untuk aspek *data privacy* (nilai tambah pembahasan).
- Simpan alasan pemilihan provider (biaya, kualitas, kemudahan) — bukan sekadar "yang populer".

## 8. Hasil yang "Boleh Gagal" (framing yang benar)

Skripsi tidak harus menunjukkan akurasi 99%. Yang dinilai adalah **kejujuran & kedalaman analisis**.
Contoh framing yang kuat:

> "Sistem mencapai F1 0,88 pada `total_amount` untuk PO digital, namun turun ke 0,71 pada PO foto.
> Penurunan terutama disebabkan kesalahan OCR pada digit (E-OCR: 62% dari error). Validasi aritmatika
> berhasil mencegah 100% error nominal masuk ke database, sehingga penurunan akurasi OCR tidak
> berujung pada data keuangan yang salah — melainkan pada bertambahnya beban review operator."
