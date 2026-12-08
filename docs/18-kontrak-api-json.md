# 18 — Kontrak JSON API (`/api/*`)

Dokumen ini menjelaskan **janji** yang dipegang rute `/api/*`, dan cara janji itu diuji.
Spesifikasi lengkapnya ada di [`api/openapi.yaml`](../api/openapi.yaml) — berkas itulah
sumber kebenaran untuk bentuk data; dokumen ini menjelaskan **mengapa** bentuknya begitu.

---

## 1. Siapa yang memakai API ini

| Pemakai | Keperluan |
|---|---|
| Antarmuka SSR (Axum) | tidak memakai API — ia memanggil repository langsung |
| Spike WASM (`spike/leptos/`) | daftar PO untuk pratinjau baca-saja |
| Integrasi lain (mis. aplikasi kantor) | membaca PO dan mengirim koreksi |

Karena itu API ini **bukan** API publik: semua rute selain `/api/health` memerlukan cookie
sesi, dan penolakan untuk pengguna anonim berbentuk **JSON `401`**, bukan pengalihan HTML.
Pembeda ini disengaja: klien mesin tidak bisa "login" lewat halaman, jadi pengalihan hanya
akan membingungkan.

## 2. Daftar rute

| Metode | Path | Hak akses | Keterangan |
|---|---|---|---|
| `GET` | `/api/health` | publik | status layanan; isi identik `/healthz` |
| `GET` | `/api/stats` | sesi | angka dasbor |
| `GET` | `/api/pos` | sesi | daftar PO + filter + paginasi |
| `GET` | `/api/pos/{id}` | sesi | detail PO, item, job terakhir, nilai per field |
| `POST` | `/api/pos/{id}/review` | sesi **+ hak tulis** | kirim koreksi field/item |

Rute `POST /po/{id}/approve` **tidak** ada di API. Keputusan akhir sengaja hanya tersedia
lewat halaman review (formulir HTML) agar tidak ada klien otomatis yang bisa menyetujui PO —
invariant *human-in-the-loop* di [`docs/16`](16-keputusan-web-axum-ssr.md) §5.

## 3. Tiga keputusan bentuk data

### 3.1 Uang selalu bilangan bulat

`subtotal`, `tax_amount`, `total_amount`, `unit_price`, `line_total` bertipe **integer rupiah**.
Tidak ada `float` di jalur nominal — pembulatan biner pada uang adalah bug yang tidak terlihat
sampai selisihnya muncul di laporan. Klien yang membutuhkan tampilan "Rp 1.500.000" memformat
sendiri (lihat `rupiah()` di spike Leptos).

### 3.2 Nilai koreksi dikirim sebagai **string**

`POST /api/pos/{id}/review` menerima `"1250000"` (string), bukan `1250000` (angka). Alasannya:
nilai itu berasal dari kotak ketik pengguna, dan server harus menjalankan **fungsi parsing yang
sama** dengan formulir HTML (`build_patch`). Bila API menerima angka, aturan "1.500.000,00"
(titik ribuan, koma desimal) tidak akan pernah teruji lewat API — dua jalur validasi akan
menyimpang, dan yang menyimpang biasanya yang tidak dipakai sehari-hari.

### 3.3 Hanya perubahan nyata yang dicatat

Respons `changes` memuat field yang **benar-benar berubah**, dengan `old` dan `new`. Nilai yang
dikirim ulang tanpa perubahan tidak menghasilkan entri audit. Patch PO dan entri audit ditulis
dalam **satu transaksi**: bila penulisan audit gagal, perubahan dibatalkan — koreksi tanpa jejak
lebih berbahaya daripada koreksi yang gagal.

## 4. Bentuk galat

Semua galat memakai bentuk yang sama:

```json
{ "error": "Perlu masuk", "message": "Silakan masuk lebih dulu untuk membuka halaman ini.", "status": 401 }
```

| Status | Arti | Contoh sebab |
|---|---|---|
| `400` | masukan tidak sah | `id` bukan angka, nilai tidak dapat diurai, gagal validasi V1–V8 |
| `401` | belum masuk / sesi kedaluwarsa | cookie tidak ada atau sudah lewat masa |
| `403` | peran tidak boleh menulis | pengguna `pimpinan` mengirim koreksi |
| `404` | data tidak ada | `id` PO tidak ditemukan |
| `409` | tidak boleh dilakukan pada data ini | keputusan kedua atas PO yang sudah diputuskan |
| `429` | terlalu banyak percobaan | pembatas login |

Pesan pada `message` aman ditampilkan ke pengguna: galat internal **tidak** membocorkan jalur
berkas, potongan SQL, atau detail teknis (lihat `WebError::public_detail`).

## 5. Bagaimana kontrak ini dijaga

Dua hal bisa membuat spesifikasi menjadi bohong: rute berubah tanpa dokumen, atau dokumen
berubah tanpa rute. Keduanya diperiksa otomatis:

```bash
make api-validate          # = python3 tools/ci/cek_api.py -v
```

`tools/ci/cek_api.py` melakukan tiga hal:

1. memvalidasi struktur `api/openapi.yaml` (`openapi-spec-validator`);
2. membandingkan **setiap** rute `/api/*` di `crates/po-app/src/web/mod.rs` dengan path di
   spesifikasi (konversi `:id` → `{id}`);
3. membandingkan **metode HTTP**-nya, bukan hanya path.

Pemeriksaan ini ikut `make verify-all`, sehingga berjalan di CI setiap commit tanpa memerlukan
toolchain Rust. Menambah rute API tanpa memperbarui spesifikasi akan membuat CI merah.

## 6. Yang belum ada (dan disengaja)

| Belum | Alasan |
|---|---|
| Autentikasi token (Bearer) | seluruh klien saat ini adalah peramban dengan cookie sesi; token berarti permukaan baru (penerbitan, pencabutan, penyimpanan) yang harus diuji |
| Versi API (`/api/v1`) | belum ada klien eksternal; versi eksplisit baru berguna bila ada yang bergantung padanya |
| Webhook / notifikasi | tidak ada kebutuhan; antrean sudah ditangani worker |
| CORS | sengaja tidak diaktifkan: klien sah memakai asal yang sama lewat proxy, bukan lintas domain |
| Rate limit umum | hanya login yang dibatasi; membuka API ke publik menuntut lapisan ini lebih dulu |

Menambah salah satu di atas bukan sekadar menulis kode: perlu uji, catatan keamanan di
`SECURITY.md`, dan pembaruan `api/openapi.yaml` dalam commit yang sama.
