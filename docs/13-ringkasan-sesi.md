# Ringkasan Sesi — BAB 4 & 5 + Demo

Diperbarui: 2026-12-04 · Branch: `arena/9b14e39d-rust-po-extract`

---

## 1. Yang selesai

| Bagian | Berkas | Status |
|---|---|---|
| Bahan BAB 5 | `docs/bab5/bab5-bahan.md`, `metrics.csv` | ✅ dibangkitkan `make bab5` |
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
| Angka resmi BAB 5 | `make eval-mock` di mesin ber-Rust → `make bab5` |
| g4-8 (antrean di terminal) | tangkapan manual: `po-app extract-queue` |
| g4-1, g4-2 (arsitektur, skema) | draw.io / dbdiagram |
| g5-1 … g5-5 | dibuat dari `eval/metrics.csv` & `eval/d4/sus.csv` |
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
```

Mengambil ulang gambar g4-3…g4-7: dispatch workflow dengan `simpan_gambar=true`.
Job hanya menyimpan bila `docs/bab5/gambar/` belum berisi — supaya tidak ada lingkaran
commit → run → commit.

## 6. Kondisi CI terakhir

Commit `947333b`: 5 job hijau (build+test, lint penasihat, verify-all, e2e web,
tangkapan layar). Anotasi: 0 pada empat job; 3 **notice** pada job tangkapan layar
(laporan langkah, bukan masalah). Commit `9583d92` hanya berisi PNG, di luar `paths-ignore`,
sehingga tidak memicu run baru — tidak ada check-run untuk commit itu, dan itu memang
yang diinginkan.
