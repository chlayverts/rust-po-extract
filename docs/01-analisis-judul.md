# 01 — Analisis Judul & Kerangka Skripsi

> Dokumen ini menjelaskan **apa yang sebenarnya harus dibangun** dari judul yang sudah disetujui,
> lalu memetakannya ke bab-bab skripsi. Bacalah ini dulu sebelum menyentuh kode.

## 1. Data SK

| Item | Nilai |
|---|---|
| Nama | _(diisi sendiri)_ |
| NIM | _(diisi sendiri)_ |
| Program Studi | _(diisi sendiri)_ |
| Bentuk TA | Skripsi |
| Bidang | Artificial Intelligence |
| Metode | OCR, LLM, Prototyping |
| Nomor SK | _(diisi sendiri)_ |
| Tanggal SK | _(diisi sendiri)_ |
| Catatan SK | **Jangan mengubah judul** — sudah divalidasi Prodi |

**Judul:**
> IMPLEMENTASI LARGE LANGUAGE MODEL DAN OPTICAL CHARACTER RECOGNITION UNTUK EKSTRAKSI
> INFORMASI PURCHASE ORDER PADA SISTEM ADMINISTRASI PENGADAAN BERBASIS WEB

## 2. Bedah Judul (setiap frasa = satu kewajiban teknis)

| Frasa pada judul | Arti teknis | Bukti yang harus ada di skripsi |
|---|---|---|
| **Implementasi** | Bukan sekadar studi literatur — harus ada artefak perangkat lunak yang berjalan | Aplikasi web + source code + screenshot + URL/demo |
| **Large Language Model** | LLM dipakai untuk *mengubah teks bebas → data terstruktur*, bukan untuk chatbot | Modul `po-llm`, prompt yang dipakai, pemilihan model, pengukuran akurasi per field |
| **Optical Character Recognition** | Gambar/scan/foto PO → teks | Modul `po-ocr`, preprocessing, akurasi OCR (CER/WER) |
| **Ekstraksi Informasi** | Mengenali entitas: nomor PO, tanggal, vendor, item, qty, harga, pajak, total | Skema JSON PO + cara validasi |
| **Purchase Order** | Domain dokumen yang spesifik: tabel item, perhitungan uang, PPN | Aturan bisnis PO Indonesia (PPN, NPWP, termin) |
| **Sistem Administrasi Pengadaan** | Bukan cuma "alat ekstrak", tapi **sistem** dengan database, CRUD, user, arsip | CRUD PO, master supplier, dashboard, riwayat ekstraksi |
| **Berbasis Web** | Diakses lewat browser | Axum 0.7 (HTML dari server) + JSON API: halaman unggah, review, daftar detail PO; tanpa JavaScript di klien (Leptos/WASM ditunda — `docs/16`) |

**Konsekuensi penting:** nilai skripsi ini **bukan** pada "bisa memanggil API LLM", tapi pada
**rantai pipeline end-to-end + validasi + human-in-the-loop + pengukuran akurasi**.
Di situlah kebaruan dan pembeda dari proyek tutorial.

## 3. Latar Belakang (bahan Bab 1)

Poin yang bisa dipakai (silakan dikembangkan dengan sitasi):

1. Pengadaan barang/jasa di instansi dan UMKM masih banyak memakai PO berbentuk PDF/scan/foto
   hasil kiriman vendor via WhatsApp atau email.
2. Proses rekapitulasi manual (mengetik ulang nomor PO, item, harga ke Excel) memakan waktu,
   rawan *typo*, dan menyulitkan pelaporan.
3. OCR konvensional (Tesseract) menghasilkan teks mentah yang **belum terstruktur** dan
   rentan salah pada tabel multi-kolom.
4. LLM memiliki kemampuan *information extraction* dan *reasoning* terhadap layout teks,
   tetapi **cenderung berhalusinasi** (mengarang angka) sehingga tidak boleh dipercaya langsung.
5. Karena itu dibutuhkan **sistem** yang menggabungkan OCR → LLM → **validasi aritmatika** →
   **review manusia**, agar hasil ekstraksi layak dipakai untuk administrasi keuangan.

## 4. Rumusan Masalah

1. Bagaimana merancang pipeline ekstraksi informasi PO yang menggabungkan OCR dan LLM
   pada sistem administrasi pengadaan berbasis web?
2. Bagaimana merancang mekanisme validasi dan koreksi hasil ekstraksi agar data PO
   yang tersimpan akurat dan dapat diaudit?
3. Seberapa baik akurasi (precision, recall, F1) ekstraksi per field yang dihasilkan
   sistem dibandingkan proses input manual?

## 5. Tujuan

1. Membangun sistem administrasi pengadaan berbasis web yang mampu mengubah berkas PO
   (PDF/gambar) menjadi data terstruktur secara otomatis.
2. Merancang lapisan validasi (aritmatika, format, rentang nilai) dan antarmuka
   *human-in-the-loop* untuk verifikasi hasil ekstraksi.
3. Mengukur dan menganalisis akurasi ekstraksi per field serta efisiensi waktu input.

## 6. Batasan Masalah (WAJIB ditulis, ini pelindung saat sidang)

- Dokumen uji: **PO berbahasa Indonesia/Inggris**, format PDF digital dan hasil scan/foto,
  dengan **satu tabel item per halaman** (bukan multi-halaman kompleks di iterasi pertama).
- Tidak menangani tanda tangan digital/asli, tidak melakukan verifikasi keaslian dokumen.
- Tidak terintegrasi ke sistem e-Procurement nasional (SPSE/LKPP) atau ERP pihak ketiga.
- Pajak yang dihitung terbatas pada **PPN** (dan PPh 23 opsional sebagai catatan),
  tidak menghitung PPh 21/22 atau e-Bupot.
- LLM diakses via API pihak ketiga (cloud) — **tidak melatih model dari nol**;
  kontribusi ada pada *prompt engineering*, *schema design*, dan *validasi*, bukan pada arsitektur model.
- Pengguna sistem dibatasi 3 peran: Admin, Staf Pengadaan, Pimpinan (read-only).

## 7. Kontribusi / Kebaruan (jawaban untuk penguji yang bertanya "bedanya dengan tutorial?")

1. **Pipeline berlapis dengan gerbang validasi** — hasil LLM tidak pernah langsung masuk DB;
   harus lolos cek aritmatika (subtotal, PPN, total) dan format (NPWP, tanggal, nomor PO).
2. **Confidence scoring per field** — sistem menghitung skor keyakinan + status
   (*auto-accept / review / reject*) sehingga operator tahu field mana yang perlu dicek.
3. **Human-in-the-loop dengan jejak audit** — setiap koreksi manual dicatat (nilai mesin vs nilai
   final), menjadi data evaluasi sekaligus bukti *accountability*.
4. **Evaluasi terukur pada dokumen Indonesia** — dataset PO nyata, metrik per field,
   bukan hanya "berhasil/tidak berhasil".
5. **Implementasi penuh di Rust** — performa, keamanan memori, satu binary untuk server
   (relevan sebagai kontribusi rekayasa perangkat lunak).

## 8. Pemetaan ke Bab Skripsi

| Bab | Isi | Sumber di repo |
|---|---|---|
| BAB 1 Pendahuluan | Latar belakang, rumusan, tujuan, batasan, manfaat | `docs/01` bagian 3–6 |
| BAB 2 Tinjauan Pustaka | OCR, Tesseract, LLM, prompt engineering, JSON schema, prototyping, penelitian terkait | perlu tambahan studi literatur (min. 10 jurnal) |
| BAB 3 Analisis & Perancangan | Analisis kebutuhan, use case, DFD/ERD, arsitektur, desain pipeline & prompt | `docs/02`, `docs/03`, `db/schema.sql` |
| BAB 4 Implementasi | Struktur kode, potongan kode kunci, antarmuka | `docs/04`, folder `crates/`, `web/` |
| BAB 5 Pengujian & Hasil | Dataset, skenario uji, tabel akurasi, SUS, analisis | `docs/06`, folder `eval/`, `data/` |
| BAB 6 Kesimpulan & Saran | Jawaban rumusan masalah, saran pengembangan | — |

## 9. Pertanyaan yang hampir pasti muncul di sidang (siapkan jawabannya)

1. *"Kalau OCR-nya salah, LLM-nya ikut salah dong?"* → Ya, karena itu ada gerbang validasi
   aritmatika + confidence + review manusia; sistem **tidak** mengklaim 100% otomatis.
2. *"Kenapa tidak langsung kirim gambar ke LLM multimodal?"* → Bisa, dan itu jadi **pembanding**
   (baseline) di BAB 5; pipeline OCR+LLM dipilih agar biaya lebih murah, bisa offline untuk OCR,
   dan teksnya dapat diaudit/disimpan sebagai bukti.
3. *"Kenapa Rust, bukan Python?"* → Deployment satu binary, konsumsi memori rendah, aman untuk
   server; lapisan AI tetap memakai layanan eksternal/CLI sehingga tidak kehilangan ekosistem.
4. *"Bagaimana kalau LLM mengarang angka?"* → Skema wajib, `null` bukan tebakan, temperature 0,
   dan **cek silang aritmatika**: kalau total ≠ subtotal + pajak, status jadi `review`.
