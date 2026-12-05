# Ringkasan Sesi — BAB 4 & 5 + Demo

Diperbarui: 2026-12-05 · Branch: `arena/9b14e39d-rust-po-extract` · PR #1

---

## 1. Yang selesai

| Bagian | Berkas | Status |
|---|---|---|
| Bahan BAB 5 (angka resmi) | `docs/bab5/bab5-bahan.md`, `metrics.csv` | ✅ dari `eval/metrics.csv` + manifest, mikro F1 1.000 pada 200 dokumen (§7) |
| Hasil biner E0 & E6 | `eval/metrics.csv`, `eval/report.md`, `eval/experiments/*` | ✅ di-commit balik oleh CI, bukan diketik tangan |
| Daftar gambar | `docs/bab5/lampiran-gambar.md` | ✅ + status per gambar |
| Gambar g4-3 … g4-7 | `docs/bab5/gambar/bab4/*.png` | ✅ otomatis dari CI, **5/5 ada** |
| Panduan sidang | `docs/12-panduan-demo-sidang.md` | ✅ 10 menit, per menit |
| Demo satu perintah | `make demo` → `tools/demo/sidang.sh` | ✅ |
| Log progres | `docs/progress.md` | ✅ termasuk tiga bug yang ditemukan |

Gambar yang ada sekarang berasal dari **satu run CI yang benar-benar** login →
unggah PDF sintetis → ekstraksi → koreksi → memotret. Isinya: skor keyakinan 0.95,
7 item, jejak audit berisi 1 koreksi (`payment_terms`, nilai mesin dicoret merah,
nilai final hijau).

## 2. Tiga bug yang ditemukan dari gambar (dan diperbaiki)

Ini bagian yang paling layak diceritakan di sidang — bukan karena bugnya, tetapi karena
caranya ketemu.

1. **PO tidak pernah dibuat saat hasil perlu ditinjau.** `run_job` hanya menyimpan PO
   bila lolos auto-accept. Jadi justru pada kasus yang paling sering (perlu tinjauan),
   tidak ada PO yang bisa dibuka operator. Tombol "Setujui" mati. Sekarang PO selalu
   dibuat; statusnya `auto_accepted` atau `needs_review`, dan tetap tidak ada jalur ke
   `approved` selain manusia. Uji e2e diubah agar menuntut ini.
2. **Sesi mati tepat setelah login.** Setiap halaman memasang form logout dengan
   tombol `type="submit"` di header, dan tombol itu lebih dulu di DOM. Selector
   `button[type=submit]` yang polos menekan "Keluar". Diperbaiki dengan membatasi ke
   `form[action=...]`; sesi diverifikasi lewat `GET /po` sebelum memotret.
3. **Tombol "Tinjau" di dasbor tampil kosong.** `.tbl a` (0,1,1) mengalahkan
   `.btn` (0,1,0): teks biru di atas latar biru. Uji markup tidak bisa menangkap ini;
   hanya gambar yang bisa.

Pelajaran metodologis untuk BAB 4: **uji otomatis memeriksa markup, tangkapan layar
memeriksa hasil render.** Keduanya menangkap kelas kesalahan yang berbeda.

### Bug keempat (sesi diagnosis terpisah)

`Pemasok: belum dikenali` di g4-7. Sebabnya `run_job` memanggil
`analysis_to_new_po(&analysis, None, None)` sehingga `supplier_id` selalu NULL, dan
`po_core::supplier_match` tidak pernah dipanggil di jalur mana pun — modul yang sudah
ditulis dan diuji, tetapi tidak tersambung. Sekarang PO tertaut ke master data; hanya
kecocokan kuat (NPWP sama / nama identik) yang dipakai, kecocokan samar hanya dicatat.
Nama vendor yang terbaca dari dokumen juga disimpan di catatan, supaya "tidak ada di
dokumen" tidak lagi terlihat sama dengan "ada tetapi belum dicocokkan".

Loop-nya (`tests/supplier_link.rs`) hanya bisa dijalankan di CI — sandbox tidak punya
`cargo`, dan `crates.io` tidak terjangkau. Karena log job tidak dapat diunduh dari sini,
job `build-test` sekarang mencetak tiap uji yang lulus sebagai anotasi.

## 3. Yang belum

| Hal | Cara menyelesaikan |
|---|---|
| ~~Angka resmi BAB 5~~ | ✅ selesai lewat job CI `eval-mock` (§7) |
| g4-8 (antrean di terminal) | tangkapan manual: `po-app extract-queue` |
| g4-1, g4-2 (arsitektur, skema) | draw.io / dbdiagram |
| g5-1 | ✅ `docs/bab5/gambar/bab5/f1-per-field.png` |
| g5-2 (`perbandingan.png`) | butuh ≥2 percobaan **bermetrik**: E1/E2/E3/E4b belum jalan |
| g5-3 (`ocr-cer.png`) | butuh Tesseract (`make eval-ocr`) |
| g5-4 (`kalibrasi.png`) | E6 sudah jalan; grafiknya belum dibuat dari tabel ambang |
| g5-5 (`sus.png`) | butuh `eval/d4/sus.csv` berisi jawaban responden |
| E1, E2, E3, E4b, E5, D4 | dijalankan di laptop (Tesseract / API key / responden) |
| ~~E6b (kalibrasi fixture)~~ | ✅ jalan di CI (dispatch `simpan_eval=true`), lihat §7b |
| Pratinjau dokumen di g4-6 | kosong karena Chromium headless tanpa penampil PDF; ambil manual lewat `make demo` bila ingin terisi |

## 4. Yang harus dinyatakan di teks (jangan disembunyikan)

- Panel "Dokumen asli" pada g4-6 tampak kosong — batas peramban CI, bukan bug aplikasi
  (`GET /po/:id/document` diuji 200 + `%PDF`).
- Dokumen contoh = PDF sintetis tanpa font tersemat; teks tetap terbaca ekstraktor.
- OCR/LLM mode `mock`; angka resmi dari `cargo run -p eval`.

## 5. Perintah yang sering dipakai

```bash
make demo            # siapkan + nyalakan server untuk sidang (mock, tanpa internet)
make demo-siapkan    # hanya menyiapkan
make demo-bersihkan  # hapus database demo
make bab5            # bangkitkan bahan BAB 5 + status gambar
make verify-all      # semua pemeriksaan yang tidak butuh Rust
make setup-venv      # dependensi Python di .venv (bila `pip install` global ditolak)
```

Di mesin dengan PEP 668 (`externally managed environment`), `make setup` gagal di
`pip install`. Pakai `make setup-venv`; `make bab5` sudah mencari `.venv/bin/python`
lebih dulu sehingga grafik F1 tetap dibuat.

Mengambil ulang gambar g4-3…g4-7: dispatch workflow dengan `simpan_gambar=true`.
Job hanya menyimpan bila `docs/bab5/gambar/` belum berisi — supaya tidak ada lingkaran
commit → run → commit.

## 6. Kondisi CI terakhir

PR #1: **6 job** — 5 wajib hijau (build+test, verify-all, e2e web, tangkapan layar,
lint penasihat), job `eval E0 baseline` **skipped** karena hanya jalan lewat dispatch
`simpan_eval=true`. Anotasi: 0 pada empat job; 3 **notice** pada job tangkapan layar
(laporan langkah, bukan masalah).

Dispatch `simpan_eval=true` terakhir menjalankan E0, E6, dan **E6b** lalu meng-commit
hasilnya balik ke repo. Dua catatan operasional yang sempat memakan waktu:

- commit hasil eval di CI memakai `github-actor`, sehingga push lokal selalu ditolak
  (`non-fast-forward`); `git fetch` + `rebase` sebelum push adalah langkah rutin, bukan
  tanda ada yang rusak;
- `concurrency: cancel-in-progress` membatalkan run lama ketika ada push baru. Run eval
  yang terlihat `cancelled` di tengah jalan biasanya karena itu — bukan kegagalan.

Commit yang hanya berisi PNG/eval tidak memicu run baru (`paths-ignore`) — tidak ada
check-run untuk commit itu, dan memang begitu yang diinginkan.

## 7. Angka resmi E0 (dari CI, bukan pratinjau)

Dijalankan `cargo run -p eval -- run --provider mock --out eval` di runner
(job `eval-mock`, dispatch `simpan_eval=true`), hasilnya di-commit balik ke repo sehingga
`make bab5` memakai angka sungguhan. Dataset sekarang **200 dokumen**
(88 digital, 52 scan, 44 foto, 16 rusak; 150 normal, 50 mendesak).

| Metrik | Nilai |
|---|---|
| Mikro F1 | **1.000** (TP 6.258 / FP 0 / FN 0) |
| Makro F1 | **1.000** |
| Dokumen tepat 100% | 100.0% (200/200) |
| Presisi auto-accept | 100.0% (200/200 dokumen) |
| Skor dokumen (min – maks) | **0.866 – 0.870** |
| Dokumen dengan skor < 1,0 | 200 dari 200 |
| Keputusan | otomatis 200 · review 0 |
| E1 CER / WER | 0.000 / 0.000 (teks `synthetic`, 200 sampel) |
| E7 recall mendesak | 100.0% (50/50), presisi 100%, alarm palsu 0, konflik 0 |

Seluruh 15 field F1 = 1.000, termasuk `shipping` (n=40) dan `discount` (n=28); `items.*`
n=918 per subfield.

### 7a. Yang harus dibaca bersama angka itu

1. **F1 1.000 bukan bukti ketahanan.** Provider `mock` membaca teks sintetis yang dibangun
   dari ground truth, jadi angka ini adalah **batas atas** jalur LLM, bukan akurasi sistem
   pada dokumen nyata. Tesseract tidak ada di runner sehingga tidak ada OCR sungguhan yang
   diuji; E1 karena itu melaporkan CER 0,000 dari teks `synthetic`, bukan dari Tesseract.
2. **Skor dokumen hanya 0,866–0,870.** OCR default (0,8) dan kesepakatan antar-field (0,5)
   menahan skor di bawah 1,0 untuk semua dokumen. Akibatnya lihat §7b.
3. **`temuan kritis lolos = 0` bukan hasil pengukuran validasi.** Di E0 validasi selalu
   aktif, dan `kritis_lolos` hanya bertambah ketika tidak ada temuan kritis sama sekali —
   angkanya nol karena konstruksinya. Yang mengukur itu **E5**, dan E5 belum dijalankan.

### 7b. E6 dan E6b: dua percobaan, dua pertanyaan

| | E6 (teks sintetis) | E6b (`--fixture`, data dirusak) |
|---|---|---|
| Berkas | `eval/experiments/e6-calibrate/` | `eval/fixture/experiments/e6-calibrate/` |
| Skor dokumen | 0.866 – 0.870 (lebar **0.004**, 4 nilai) | 0.737 – 0.870 (lebar **0.133**, 51 nilai) |
| Ambang terbaik | 0.70 → 200/200, presisi **100.0%** | 0.85 → 96/200, presisi **52.1%** |
| Ditolak validasi | 0 | 90 |
| Artinya | ambang di bawah skor terendah **tidak membelah data**; tabel 0,70–0,85 identik | ambang benar-benar membelah; presisi jatuh saat hasil ekstraksi rusak |

E6b sengaja ditulis ke folder terpisah supaya tidak menimpa E6, dan `susun.py` membaca
keduanya sehingga keduanya muncul di rekap `docs/bab5/bab5-bahan.md`.

Pelajaran metodologis yang layak masuk BAB 5: **tabel yang terlihat bagus bisa berarti
percobaannya tidak menguji apa pun**. Pada E6, "presisi 100% di empat ambang" terjadi
karena semua dokumen berada di atas ambang itu — bukan karena kalibrasi berhasil. Laporan
sekarang mencetak peringatan itu otomatis (lebar rentang, jumlah nilai berbeda, ambang yang
tidak membelah), dan E6b dibuat justru untuk menjawabnya.

## 8. Empat bug yang ditemukan karena angka resmi pertama masuk

Angka asli mengungkap cacat yang tidak mungkin terlihat dari pratinjau:

1. **`metrics.csv` bentuk biner ditolak.** `baca_metrics` mewajibkan kolom `percobaan`,
   padahal keluaran `eval run` menulis metrik per field saja (konteks percobaan ada di
   manifest). `make bab5` berhenti dengan "kehilangan kolom".
2. **Mikro F1 tampil 0.000.** Dihitung dari tabel field yang kosong untuk bentuk biner,
   bukan dari `result.f1_micro` di manifest. Nol di kolom itu terbaca sebagai kegagalan
   total — sekarang ada cadangan ke manifest.
3. **E6 tidak sejalan dengan E0.** Pada dataset lama (54 dokumen), E6 melaporkan
   "54/54 auto-accept, presisi 59,3%" untuk dokumen yang sama dengan E0 "28/28 benar",
   karena sapuan ambang menghitung dokumen yang di pipeline sudah **ditolak validasi**.
   Sekarang kolom `blocking` dipakai dan ditampilkan terpisah sebagai "Ditolak validasi" —
   ada uji yang mengunci perilaku ini. (Pada dataset 200, lihat §7b: masalahnya berganti
   menjadi skor yang terlalu rapat, bukan dokumen yang salah dihitung.)
4. **F1 0,000 pada `discount`/`shipping` adalah kegagalan pembangkit teks**, bukan
   ekstraktor: `synthesize_ocr_text` tidak menulis baris ongkir/diskon, dan tidak ada
   satu pun `source.txt` di dataset sehingga mode `auto` selalu memakai teks itu. Sekalian
   diperbaiki: nol pada dua field opsional itu kini dihitung TN, bukan FN (dulu 91 dari
   273 FN berasal dari sana).

Pelajaran: angka yang datang dari jalur sungguhan langsung mempertentangkan alat ukur
sendiri. Itu bukan kerugian — justru cara termurah menemukan alat ukur yang salah.

Pelajaran kedua lebih tidak nyaman: **tiga dari empat bug itu bukan di kode produksi,
melainkan di alat ukurnya** (pembaca metrik, penyusun dokumen, saklar FN/TN). Yang
paling mahal adalah bug nomor 4, karena angkanya terlihat sah: 0,000 terbaca sebagai
"sistem tidak bisa mengekstrak ongkir", padahal ongkirnya tidak pernah masuk ke
masukannya. Sebelum angka dipakai di BAB 5, periksa dulu apakah **masukannya** memuat
informasi yang dinilai — bukan hanya apakah skripnya jalan.

## 9. Tiga bug lagi yang ditemukan saat dataset naik ke 200 dan E6b ditambahkan

Pola yang sama terulang: yang rusak bukan aplikasinya, melainkan jalan menuju angka.

1. **`calibrate` mengabaikan `--fixture`.** Cabang fixture hanya ada di jalur baseline,
   sehingga `calibrate --provider mock --fixture` tetap memakai provider mock biasa.
   Gejalanya halus: laporan tetap terbentuk, angkanya tetap "masuk akal", dan skornya
   persis sama dengan E6 tanpa fixture. Sekarang provider fixture dibuat per dokumen.
2. **Mode fixture mencari folder dokumen lewat teks OCR.** Karena teks sintetis tidak
   selalu memuat id/nomor PO, pencarian gagal untuk **semua** dokumen, dan laporannya
   berbunyi "0 dokumen" — yang mudah terbaca sebagai "dataset kosong". Sekarang dipakai
   `with_fixture_doc(doc.dir)` yang tidak menebak, dan nol dokumen dilaporkan sebagai
   kegagalan, bukan sebagai hasil.
3. **E6b tidak pernah sampai ke `make bab5`.** `susun.py` hanya membaca `out/experiments`,
   sedangkan E6b ditulis ke `out/fixture/experiments` supaya tidak menimpa E6. Angkanya ada
   tetapi tidak pernah muncul di dokumen. Sekarang kedua lokasi dibaca dan E6b tampil
   sebagai baris `E6b` tersendiri.

Ditambah satu perbaikan label: peringatan daya pisah dulu memakai kalimat "barisnya identik"
untuk semua kasus. Pada data yang menyebar, kalimat itu salah dan justru menutupi temuan
sebenarnya (presisi 52,1%). Sekarang ada dua cabang: **bertumpuk** (masalah data) dan
**menyebar** (hanya mencatat ambang tertinggi yang kosong dan ambang di bawah skor
terendah).
