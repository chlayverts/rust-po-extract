# 09 — Lapisan Web & Alur Ulasan (Human-in-the-Loop)

Dokumen ini menjelaskan antarmuka web sistem: apa yang dibangun, mengapa dipilih
demikian, dan bagaimana setiap koreksi operator menjadi **bukti penelitian** — bukan
sekadar perubahan data.

> Ringkas: halaman `/po/:id/review` adalah kontribusi inti skripsi ini pada sisi
> rekayasa. Ia menjembatani keluaran probabilistik model (LLM + OCR) dengan
> **pertanggungjawaban administratif** (siapa mengubah apa, kapan, dari nilai apa).

---

## 1. Posisi lapisan web dalam alur sistem

```
   Berkas PO
      │
      ▼
  [ OCR ]  ── Tesseract / mock ──► teks
      │
      ▼
  [ LLM ]  ── OpenAI / Gemini / Groq / mock ──► JSON kandidat field
      │
      ▼
  [ Validasi V1–V8 + skor keyakinan ]  (crates/po-core)
      │
      ├── temuan kritis ──────────────► needs_review
      ├── skor ≥ 0.85 ───────────────► auto_accepted
      └── selain itu ────────────────► needs_review
      │
      ▼
  [ HALAMAN REVIEW ]  ←── manusia memeriksa, mengoreksi, memutuskan
      │                    setiap koreksi → audit_entries
      ▼
  approved / rejected
```

Dua hal yang **tidak** dilakukan sistem: (1) tidak pernah menetapkan status `approved`
sendiri; (2) tidak menyembunyikan nilai yang salah. Nilai mesin dan nilai final
ditampilkan berdampingan di halaman review.

---

## 2. Keputusan teknologi

### 2.1 SSR (Axum + HTML) lebih dulu, Leptos menyusul

| Aspek | SSR (dipilih) | SPA Leptos (ditunda) |
|---|---|---|
| Halaman inti = formulir koreksi | cocok, langsung | perlu state management |
| Berfungsi tanpa JavaScript | ya | tidak |
| Risiko kode tanpa kompilasi | rendah | tinggi |
| Biaya awal | satu crate | toolchain wasm + trunk |

Alasan utamanya jujur dan praktis: halaman review pada dasarnya **tabel + input**.
SSR menyelesaikan itu dengan ±250 baris `templates.rs` + handler Rust yang mudah diaudit. Leptos tetap
dikonsumsi lewat **JSON API** yang sudah tersedia (`/api/po`, `/api/pos/:id`,
`/api/pos/:id/review`) sehingga antarmuka reaktif dapat dibangun belakangan **tanpa
mengubah backend**.

### 2.2 Tanpa mesin template eksternal

HTML disusun fungsi Rust di `web/templates.rs`. Konsekuensi yang disengaja:

- **tidak ada** direktori template yang harus ada saat build;
- **semua** nilai dinamis melewati satu fungsi `esc()` — tidak ada jalur yang bisa
  melewati escape (XSS) karena tidak ada sintaks template yang perlu diingat;
- mudah ditunjukkan saat sidang: “baris ini yang meng-escape; lihat test-nya”.

### 2.3 Sesi di server, kata sandi argon2id

- Cookie hanya memuat **token acak 256-bit**; data sesi (peran, masa berlaku) ada di
  tabel `sessions` yang baru (migrasi `0002_sessions.sql`).
- Token disimpan **dalam bentuk hash SHA-256**: bocornya isi tabel tidak langsung
  memberi sesi aktif.
- Kata sandi memakai **argon2id** (m=19456 KiB, t=2, p=1) — lambat dan berbiaya memori,
  sesuai rekomendasi OWASP.
- **Logout mencabut akses seketika** (baris sesi dihapus). Ini keunggulan nyata
  dibanding token self-contained seperti JWT.

### 2.4 Peran & hak akses (RBAC)

| Aksi | Admin | Staf | Pimpinan |
|---|---|---|---|
| Lihat dasbor, daftar, detail, review | ✓ | ✓ | ✓ |
| Koreksi field & item | ✓ | ✓ | — |
| Unggah dokumen | ✓ | ✓ | — |
| Setujui / tolak PO | ✓ | ✓ | — |

Pimpinan sengaja hanya-baca: pemisahan tugas (segregation of duties) yang lazim pada
sistem pengadaan. Diuji sebagai unit test (`po-auth`: `sesi_pimpinan_tidak_boleh_menulis`).

---

## 3. Peta halaman

| Rute | Metode | Fungsi | Berkas |
|---|---|---|---|
| `/` | GET | Dasbor: kartu statistik + antrean tinjauan | `handlers/dashboard.rs` |
| `/login` | GET/POST | Form masuk & verifikasi | `handlers/auth.rs` |
| `/logout` | POST | Hapus sesi + cookie | `handlers/auth.rs` |
| `/po` | GET | Daftar PO: filter status + **prioritas**, cari nomor, paginasi 20/hal; urut mendesak dulu | `handlers/po_list.rs` |
| `/po/:id` | GET | Detail: identitas, nominal, item, riwayat job, audit | `handlers/po_detail.rs` |
| `/po/:id/review` | GET | **Form koreksi** + ringkasan keputusan mesin | `handlers/review.rs` |
| `/po/:id/review` | POST | Simpan koreksi → `audit_entries` | `handlers/review.rs` |
| `/po/:id/approve` | POST | Setujui / tolak (keputusan manusia) | `handlers/review.rs` |
| `/upload` | GET/POST | Unggah PDF/PNG/JPG ke antrean | `handlers/upload.rs` |
| `/healthz` | GET | Status server + database | `handlers/health.rs` |
| `/metrics` | GET | Metrik teks (Prometheus): jumlah permintaan per kelas status, umur proses, ukuran pembatas login. **Tanpa autentikasi** oleh aplikasi; `deploy/Caddyfile` membalas `403` untuk jaringan luar | `web/metrics.rs` |
| `/api/stats` | GET | Statistik JSON | `handlers/api.rs` |
| `/api/pos` | GET | Daftar JSON (`page`, `per_page` ≤ 100, `status`, **`priority`**, `q`); item memuat `priority` + `priority_source` | `handlers/api.rs` |
| `/api/pos/:id` | GET | Detail + item + job + field JSON | `handlers/api.rs` |
| `/api/pos/:id/review` | POST | Kirim koreksi (butuh hak tulis) | `handlers/api.rs` |
| `/api/health` | GET | Status JSON | `handlers/api.rs` |

---

### 3.1 Prioritas di antarmuka

Badge prioritas tampil di daftar PO, dasbor, dan halaman review. Yang perlu dipertahankan
bukan badge-nya, melainkan tiga hal di belakangnya:

1. **Urutan antrean** — `ORDER BY (priority='urgent') DESC, po_date DESC`. Dokumen mendesak
   tidak boleh turun ke bawah hanya karena datang belakangan; itu satu-satunya alasan fitur
   ini ada.
2. **Asal label** — halaman review menampilkan `priority_source` (`dokumen`/`manual`/
   `dataset`) di samping nilai. Tanpa itu, reviewer tidak tahu apakah label berasal dari
   berkas atau dari orang lain.
3. **Koreksi manual tercatat** — mengubah prioritas di form review menulis `priority_source
   = manual` dan satu baris `audit_entries`, sama seperti koreksi field lain.

---

## 4. Halaman review — mekanika yang perlu dipertahankan

### 4.1 Tiga kolom informasi per field

```
 Nomor PO        [ PO/2026/00012 ]  (badge 0.97)   [ PO/2026/00012 ]
 label            nilai mesin + keyakinan           input nilai final
```

- **Badge keyakinan** berasal dari `extraction_fields.confidence` hasil pipeline, bukan
  tebakan UI: ≥ 0.95 hijau, ≥ 0.80 kuning, di bawahnya merah.
- Bila nilai mesin ≠ nilai tersimpan saat ini, muncul penanda **“dikoreksi”** — tanda
  bahwa operator sudah pernah mengubahnya.
- Bila `validation_flags` tidak kosong, temuan validasi (V1–V8) ditampilkan di sebelah
  nilai mesin.

### 4.2 Hanya perubahan nyata yang dicatat

`build_patch` membandingkan setiap nilai formulir dengan nilai tersimpan. Field yang
tidak berubah **tidak** masuk patch. Akibatnya:

- `audit_entries` tidak dipenuhi entri “nilai sama”;
- jumlah koreksi = jumlah baris audit `corrected`, sehingga dapat dilaporkan langsung
  di BAB 5 tanpa pembersihan data.

Form mengirim seluruh field sekaligus (perilaku HTML standar); penyaringan dilakukan di
server, bukan di JavaScript — server tetap benar walau JavaScript dimatikan.

### 4.3 Pembulatan & format uang

- Kolom nominal menerima `1250000` maupun `1.250.000` (fungsi `po_core::money::parse_rupiah`).
- Nilai **kosong berarti “tidak diubah”**, bukan nol. Membedakan keduanya penting:
  nol adalah nilai sah (mis. pengiriman gratis).
- Kolom nominal disimpan sebagai `INTEGER`; patch membawa `i64`, bukan string.

### 4.4 Keputusan akhir terpisah dari koreksi

Tombol **Setujui / Tolak** berada pada form terpisah. Alasannya:

1. niat pengguna berbeda (menyimpan koreksi vs menetapkan status);
2. status `approved` hanya boleh muncul dari tindakan eksplisit manusia;
3. tiap keputusan menulis satu entri audit `accepted`/`rejected` beserta status lama.

---

## 5. Keamanan yang diterapkan (dan batasnya)

| Risiko | Mitigasi | Letak |
|---|---|---|
| XSS | semua nilai dinamis melalui `esc()`; diuji dengan muatan `<img onerror>` | `templates.rs` |
| SQL injection | nilai filter & update selalu **parameter terikat**; `ORDER BY` tidak dapat dikendalikan pengguna | `po-db::repo` |
| Path traversal (unggah) | berkas disimpan dengan nama **hash**; komponen jalur dibuang dari nama tampilan | `upload.rs` |
| Open redirect | `/login?next=` hanya menerima jalur internal (`/...`, bukan `//` atau `\`) | `auth.rs` |
| Brute force | pembatas dalam aplikasi: 10 kegagalan / 15 menit per (IP + akun), plus 50 per IP; diperiksa **sebelum** sandi diverifikasi → `429` | `handlers::auth::LoginLimiter` |
| Brute force lintas replika | hitungan disimpan di Redis bila `REDIS_URL` disetel (bawaan `docker-compose.yml`), sehingga dua replika berbagi jatah dan restart tidak menghapusnya. Redis mati → jatuh ke memori proses + `po_login_pembatas_galat_total` naik | `web::pembatas_login` |
| Brute force — bukti | uji unit memakai server Redis palsu (protokol dikirim/dibaca byte demi byte); uji integrasi `tests/redis_sungguhan.rs` memakai **Redis asli** di CI: dua instance berbagi hitungan, dan `PEXPIRE` membuat kunci benar-benar kedaluwarsa setelah jendela lewat | `crates/po-app/tests/redis_sungguhan.rs` |
| Memori pembatas | peta kunci dibatasi **8.192** entri, disapu tiap 512 sisipan (bukan tiap panggilan), kunci memotong email di 120 karakter; di Redis kunci diringkas sidik jari FNV-64 (16 heksadesimal) | `LoginLimiter`, `sapu()`, `sidik()` |
| CSRF | POST/PUT/PATCH/DELETE diperiksa terhadap `Sec-Fetch-Site`, `Origin`, lalu `Referer`; asal asing → `403` | `web::csrf_guard` |
| Kebocoran detail internal | halaman galat tidak menampilkan pesan database; detail hanya di log | `handlers::WebError` |
| Akses tanpa sesi | setiap handler yang mengubah data memanggil `require_write()` | `po-auth` |

**Batas yang harus dinyatakan jujur di BAB 6:**

- cookie memakai `Secure` **hanya** bila `COOKIE_SECURE=1` (demo berjalan di
  `http://localhost`, dan cookie `Secure` di HTTP polos dibuang peramban);
- pembatas login memakai Redis **hanya** bila `REDIS_URL` diisi (compose mengisinya);
  tanpa itu ia per proses, dan jendela Redis bersifat tetap sehingga di batas jendela
  penyerang bisa mendapat hingga dua kali batas;
- CSRF dijaga dengan verifikasi `Origin`/`Referer`/`Sec-Fetch-Site`, **bukan** token
  per-formulir. Ini menutup pengiriman formulir lintas-situs di peramban modern;
  token tetap disarankan bila nanti ada klien non-peramban yang mengirim cookie;
- unggahan hanya divalidasi dari ekstensi + tanda tangan sihir berkas (bukan antivirus).

---

## 6. Alur unggah → ekstraksi (mengapa tidak satu tombol)

Ekstraksi memakan detik hingga puluhan detik (OCR + panggilan LLM). Menjalankannya di
dalam request HTTP akan menahan koneksi dan membuat browser tampak menggantung.
Karena itu alurnya **antrean**:

```bash
# 1. unggah lewat /upload  → berkas disimpan sebagai <sha256>.<ext>
# 2. jalankan ekstraksi dari terminal
cargo run -p po-app -- extract data/uploads/<sha256>.pdf --json

# 3. tinjau hasilnya di web
cargo run -p po-app -- serve --bind 0.0.0.0:3000
```

Ini juga keputusan metodologis: ekstraksi yang dijalankan dari CLI **mudah direproduksi**
(parameter tercatat, dapat diulang berkali-kali untuk eksperimen E1–E6), sedangkan tombol
“ekstrak sekarang” menyembunyikan parameter di balik antarmuka.

---

## 7. Konfigurasi & menjalankan

```bash
# 1. siapkan database
cargo run -p po-app -- migrate
cargo run -p po-app -- seed-synthetic     # 200 PO sintetis (50 mendesak)

# 2. buat akun (kata sandi tidak disimpan di riwayat shell)
PO_PASSWORD='Rahasia123!' cargo run -p po-app -- \
    create-user --email admin@pengadaan.local --name Administrator --role admin
PO_PASSWORD='Rahasia123!' cargo run -p po-app -- \
    create-user --email pimpinan@pengadaan.local --name Pimpinan --role pimpinan

# 3. jalankan server
cargo run -p po-app -- serve                 # 0.0.0.0:3000 (default)
BIND_ADDR=127.0.0.1:8080 cargo run -p po-app -- serve
```

Variabel lingkungan yang relevan:

| Variabel | Arti | Default |
|---|---|---|
| `BIND_ADDR` | alamat bind server | `0.0.0.0:3000` |
| `DATABASE_URL` | lokasi SQLite | `sqlite://db/app.db` |
| `UPLOAD_DIR` | folder antrean unggahan | `./data/uploads` |
| `OCR_ENGINE` | `mock` atau `tesseract` | `mock` |
| `LLM_PROVIDER` | `mock`/`openai`/`gemini`/`groq` | `mock` |
| `PO_PASSWORD` | kata sandi untuk `create-user`/`reset-password`/`hash-password` | — |

**Akun contoh di `db/seed.sql` tidak dapat dipakai masuk** — hash-nya placeholder yang
sengaja valid secara sintaks agar login menghasilkan “sandi salah”, bukan galat 500.
Buat akun nyata dengan `create-user`.

Bila kata sandi sebuah akun hilang, **jangan membuat akun kedua** — setel ulang yang sudah ada.
Akun kembar dengan email mirip justru membuat kebingungan "akun mana yang dipakai":

```bash
cargo run -p po-app -- users      # id, email, nama, peran, aktif — tanpa hash sandi
PO_PASSWORD='RahasiaBaru123!' cargo run -p po-app -- \
    reset-password --email admin@pengadaan.local
```

`reset-password` juga **mencabut seluruh sesi** akun itu, sehingga perangkat yang sudah login
harus masuk lagi — itu memang tujuannya bila sandi diganti karena diduga bocor. Di Docker,
awali perintahnya dengan `docker compose exec app`.

### Bila ekstraksi gagal

Worker mencoba ulang sendiri **dua kali** untuk kegagalan yang bersifat sesaat (LLM menjawab
429/5xx, Tesseract kehabisan memori), dengan jeda 30 detik lalu 2 menit. Kegagalan yang pasti
berulang — PDF terenkripsi, teks hasil pindai terlalu pendek, keluaran model yang tidak sesuai
skema — **tidak** diulang otomatis: mengulanginya hanya membakar biaya dan menyembunyikan
masalah dari operator.

Setelah tiga kegagalan, job menjadi final dan dasbor menampilkan peringatannya. Setelah
penyebabnya diperbaiki (API key, berkas dipindai ulang), beri satu kesempatan lagi:

```bash
docker compose exec app po-app retry-failed     # ≤10 detik kemudian diproses worker
docker compose logs -f worker                   # pantau
```

Satu permintaan = satu kesempatan. Itu disengaja: tombol yang terus menghidupkan antrean akan
membuat berkas yang memang tidak bisa diproses berputar selamanya.

---

## 8. Bukti yang dapat dikutip di skripsi

| Klaim | Bukti |
|---|---|
| Semua keluaran pengguna di-escape | `templates.rs::tests::escape_*`, `layout_judul_dengan_tag_tidak_bocor` |
| Badge keyakinan mengikuti ambang pipeline | `templates.rs::badge_keyakinan_*` |
| Pimpinan tidak dapat menulis | `po-auth::tests::sesi_pimpinan_tidak_boleh_menulis` |
| Token sesi disimpan sebagai hash | `po-auth::tests::hash_token_memakai_sha256` |
| Hanya perubahan nyata yang diaudit | `review.rs::form_tanpa_perubahan_menghasilkan_patch_kosong` |
| Item PO lain tidak dapat dikoreksi | `review.rs::item_milik_po_lain_ditolak` |
| Tanggal & nominal divalidasi domain | `review.rs::tanggal_tidak_valid_ditolak`, `nominal_negatif_dan_sampah_ditolak` |
| Open redirect tertutup | `auth.rs::open_redirect_ditolak` |
| Path traversal tertutup | `upload.rs::nama_berkas_tidak_bisa_memuat_jalur` |

Pemeriksaan cepat tanpa toolchain Rust:

```bash
python3 tools/web/preview_web.py
```

---

## 9. Yang belum dikerjakan (jujur)

1. **Leptos/WASM**: belum ada; JSON API sudah siap sebagai kontrak. Alasan, pagar, dan pemicu peninjauannya: `docs/16`.
2. **CSRF token** eksplisit: belum; lihat §5.
3. **Halaman admin pengguna**: belum ada; pengguna dibuat lewat CLI.
4. **Pratinjau dokumen asli di samping form**: belum ada. Ini yang paling terasa
   kurang saat mengoreksi hasil OCR — rencana berikutnya adalah panel PDF di kiri dan
   form di kanan, dengan kotak pembatas (`bbox`) dari `extraction_fields` disorot.
5. **Worker ekstraksi**: masih manual (CLI). Antrean otomatis butuh proses latar.
