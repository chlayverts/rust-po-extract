# 19 — Lembar Kerja Pilot (Data Manusia untuk BAB 5)

Dokumen ini bukan teori. Isinya: **apa yang dikerjakan, dalam urutan apa, dan apa yang ditulis
ke mana**, supaya setelah pilot Anda punya angka untuk BAB 5 tanpa harus menyusun ulang apa pun.

Beda empat hal yang sering tertukar:

| Kegiatan | Datanya | Menjawab |
|---|---|---|
| `make e2e` (CI) | sintetis | apakah sistem masih jalan? |
| Demo sidang (`docs/12`) | sintetis | apakah alurnya bisa diperlihatkan? |
| `cargo run -p eval` | 200 dokumen sintetis | akurasi pada data terkendali |
| **pilot (dokumen ini)** | **PO nyata + responden nyata** | **apakah berguna bagi manusia?** |

Pilot adalah satu-satunya yang tidak bisa dijalankan mesin, dan satu-satunya yang menjawab
pertanyaan penguji: *"datanya sintetis — bagaimana dengan aslinya?"*

---

## Ringkasan (7 langkah, ~2 minggu)

| # | Langkah | Perkiraan |
|---|---|---|
| 1 | Izin + anonimisasi + janji kerahasiaan | 1–2 hari |
| 2 | Kumpulkan 20–50 PO nyata → `data/ground_truth/` | 3–5 hari |
| 3 | Isi `expected.json` per dokumen (+ verifikasi 2 orang untuk 5 dokumen) | 3–5 hari |
| 4 | Jalankan sistem pada tiap PO, catat waktu | 1–2 hari |
| 5 | Kumpulkan kuesioner SUS (≥ 5 responden) | 1 hari |
| 6 | `make d4-cek` → `make d4-sus` → `make d4-waktu` | 1 jam |
| 7 | `make bab5` → tempel ke naskah | 1 jam |

Yang menghasilkan **angka**: langkah 2–5. Yang menghasilkan **tabel**: langkah 6–7.
Melewatkan langkah 2–5 berarti langkah 6–7 hanya memproses berkas kosong.

---

## A. Sebelum menyentuh data orang: izin & anonimisasi

1. **Minta izin tertulis** ke instansi/kepala bagian, sebutkan: tujuan (skripsi), data apa
   (PO), siapa yang melihat (Anda + pembimbing), dan bagaimana disimpan (lokal).
2. **Anonimisasi sebelum disalin ke repo.** Yang diganti: nama perusahaan pemasok, nama
   instansi, alamat, NPWP, nama/telepon/email penanda tangan.
   Yang **tidak** boleh diubah: **angka** (kuantitas, harga satuan, total, tanggal). Angka
   adalah isi uji; mengubahnya membuat akurasi tidak bermakna.
3. **Berkas hasil anonimisasi** disimpan sebagai PDF/gambar baru, bukan PDF asli yang disunting
   teksnya — supaya yang diuji sistem adalah dokumen sebagaimana dipindai.
4. Kalau izin tidak turun: gunakan PO kampus/dosen yang Anda berhak pakai, dan **tulis apa
   adanya** komposisi responden di naskah. Kejujuran ini nilainya lebih tinggi daripada klaim
   "instansi besar" yang tidak bisa dipertanggungjawabkan.

> `data/` masuk `.gitignore`. Data mentah tidak masuk git; yang masuk hanya angka hasil.

---

## B. Menyiapkan dokumen uji & *ground truth*

Struktur yang sudah dipakai repo ini (lihat `docs/06` §1):

```
data/ground_truth/PO-001/
├── source.pdf      # hasil anonimisasi
├── expected.json   # jawaban benar (format = RawExtraction)
└── notes.md        # kondisi dokumen: bersih / scan miring / foto HP, dan catatan
```

`expected.json` memakai format yang sama dengan hasil ekstraksi mesin, sehingga bisa dibandingkan
field per field. Cara tercepat mengisinya: jalankan sistem pada dokumen itu, lalu **koreksi**
hasilnya sampai benar dan simpan sebagai `expected.json`. Yang dinilai adalah kemampuan sistem,
bukan kemampuan Anda mengetik ulang.

**Aturan yang harus ditulis di metodologi:** dua orang mengisi `expected.json` untuk **5 dokumen
yang sama**, lalu hitung kesepakatannya — `make eval-kesepakatan` (persentase + Cohen's kappa).
Sebelum menjalankan eksperimen, `make eval-siap` menunjukkan apa yang masih kurang. Satu orang yang mengisi semuanya tetap sah, tapi harus
disebut sebagai keterbatasan — *"ground truth diisi oleh peneliti, tidak diverifikasi pihak kedua
untuk seluruh dokumen"*.

Kategori yang perlu ada (proporsi mengikuti kondisi nyata di instansi Anda):

| Kategori | Saran jumlah | Kenapa |
|---|---|---|
| PDF digital (teks asli) | 10 | kasus termudah, pembanding |
| Scan bersih 300 DPI | 10 | kasus paling umum |
| Foto HP (miring, ada bayangan) | 5 | uji ketahanan nyata |
| Dokumen rusak/kosong | 2–3 | bukti sistem menolak dengan pesan jelas |

20–50 dokumen cukup. Di bawah 20, tabel akurasi per kategori jadi terlalu tipis untuk
dibicarakan; di atas 50, waktu anotasi Anda habis di situ saja.

---

## C. Mengukur waktu (manual vs sistem)

Yang diukur: **detik dari dokumen dibuka sampai datanya tersimpan** — bukan waktu sistem
memproses. Proses mesin berjalan sementara operator memeriksa; yang dirasakan manusia adalah
total.

1. **Set dokumen yang sama** untuk kedua kondisi. Membandingkan 20 PO berbeda membuat
   perbedaan waktu tidak bisa dipisahkan dari perbedaan kesulitan dokumen.
2. **Satu responden, dua kondisi** (idealnya). Kalau tidak mungkin, catat siapa mengerjakan apa
   dan sebutkan sebagai keterbatasan — uji Wilcoxon mengasumsikan pasangan.
3. **Urutan diseimbangkan**: separuh responden kerjakan manual dulu, separuh sistem dulu.
   Tanpa ini, kondisi kedua selalu lebih cepat karena belajar — bukan karena sistem.
4. **`field_dikoreksi`**: jumlah field yang harus diperbaiki operator setelah mesin mengisi.
   Untuk kondisi manual, isi `0`. Angka ini yang menunjukkan apakah sistem benar-benar
   menghemat waktu atau hanya memindahkan pekerjaan.
5. **Stopwatch, bukan perkiraan.** Satu baris per (skenario, PO) di `eval/d4/waktu.csv`.

---

## D. Kuesioner SUS

1. `make d4-contoh` → `eval/d4/kuesioner-sus.md` siap dicetak (10 pernyataan, skala 1–5).
2. **Jangan menjelaskan sistem sebelum mengisi**; SUS mengukur kesan setelah memakai, bukan
   setelah dipresentasikan.
3. Minimal **5 responden**; 10–15 lebih baik. Di bawah 5, interval kepercayaan menjadi sangat
   lebar sehingga tidak bisa disimpulkan apa pun.
4. Isi `eval/d4/sus.csv`: satu baris per responden, `q1..q10` bernilai bulat 1–5.
   Kolom catatan boleh ditambah, tidak mengganggu perhitungan.
5. Interpretasi yang dipakai repo ini: skor ≥ 70 = *acceptable* (lihat `docs/05`).

---

## E. Periksa sebelum menghitung

```bash
make d4-cek
```

Pemeriksa ini menangkap kesalahan yang **tidak** menggagalkan perhitungan tetapi membuat
angkanya salah:

| Kesalahan | Akibat kalau lolos |
|---|---|
| satu sel `q` kosong / bernilai 6 | skor SUS responden itu salah, atau responden dibuang diam-diam |
| `responden` kembar | responden sama dihitung dua kali |
| PO hanya diukur pada satu skenario | uji berpasangan membuang PO itu tanpa pemberitahuan |
| `detik` kosong / `3o0` (huruf o) | rata-rata meleset atau perhitungan gagal |
| pasangan (skenario, po) kembar | satu pengukuran dihitung dua kali |

---

## F. Menghitung & memasukkan ke naskah

```bash
make d4-cek      # bentuk CSV benar
make d4-sus      # skor SUS + interval kepercayaan 95 %
make d4-waktu    # manual vs sistem + Wilcoxon berpasangan
make bab5        # merangkum semuanya ke docs/bab5/
```

Tabel yang dihasilkan bukan diketik ulang: grafik dibuat **dari** laporan Rust dan CSV yang sama,
supaya gambar dan tabel di naskah tidak mungkin berbeda.

---

## G. Yang wajib ditulis apa adanya di naskah

Bukan kelemahan — ini yang membuat hasil Anda bisa dipercaya:

- jumlah responden dan komposisinya (staf instansi? mahasiswa? campuran),
- satu instansi/satu unit kerja, bukan sampel acak nasional,
- siapa mengisi *ground truth* dan berapa dokumen yang diverifikasi pihak kedua,
- dokumen dianonimkan: apa yang diganti, apa yang tidak,
- SUS mengukur **persepsi** kegunaan, bukan produktivitas terukur; produktivitas datang dari
  data waktu,
- kegagalan sistem yang terjadi selama pilot (kalau ada) — daftarnya justru bahan diskusi BAB 5.

---

## H. Checklist

**H-7**
- [ ] izin tertulis diminta
- [ ] 20–50 PO terkumpul dan dianonimkan
- [ ] `data/ground_truth/PO-00x/` terisi `source.pdf` + `notes.md`
- [ ] aplikasi jalan di mesin sendiri (`make setup`, `cargo run -p po-app -- serve`)

**H-1**
- [ ] `expected.json` lengkap; 5 dokumen diverifikasi orang kedua
- [ ] kuesioner tercetak (responden × 1 lembar)
- [ ] stopwatch / HP siap, lembar waktu tercetak
- [ ] `make d4-contoh` dijalankan, `eval/d4/` ada

**Hari-H**
- [ ] responden diberi tahu tujuannya, bukan cara memakai
- [ ] urutan kondisi diseimbangkan
- [ ] setiap selesai satu PO, langsung dicatat (jangan menunda)

**Setelah**
- [ ] `make d4-cek` → `make d4-sus` → `make d4-waktu` → `make bab5`
- [ ] keterbatasan di §G ditulis di BAB 3/5
