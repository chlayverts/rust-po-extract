# Kebijakan Keamanan

Sistem Administrasi Pengadaan (ekstraksi PO) adalah perangkat penelitian skripsi yang
dipakai di lingkungan kampus. Berkas ini menjelaskan versi yang didukung dan cara
melaporkan masalah keamanan — bukan janji SLA komersial.

## Versi yang didukung

| Versi | Didukung | Catatan |
| --- | --- | --- |
| `main` (HEAD) | ✅ | Satu-satunya versi yang menerima perbaikan keamanan |
| Tag rilis `0.1.x` | ✅ | Perbaikan diporting bila menyangkut data PO |
| Commit/branch lain | ❌ | Termasuk branch eksperimen dan hasil `arena/**` |

Tidak ada dukungan untuk versi lama di luar tabel ini: proyek ini tidak memelihara
beberapa jalur rilis sekaligus.

## Melaporkan kerentanan

**Jangan** membuka issue publik untuk kerentanan yang belum diperbaiki.

1. Laporkan lewat **GitHub Security Advisories** pada repositori ini
   (*Security → Report a vulnerability*). Jalur ini bersifat privat antara pelapor dan
   pengelola.
2. Bila kanal itu tidak tersedia, hubungi pengelola repositori secara langsung
   (kontak tertera di `README.md`) dan sebutkan "kerentanan keamanan" pada subjek.

Sertakan: versi/commit yang diuji, langkah reproduksi, dampak yang mungkin, dan
(bila ada) usulan perbaikan. Jangan menyertakan data PO sungguhan atau kunci API.

### Yang dapat diharapkan

| Tahap | Target waktu |
| --- | --- |
| Konfirmasi laporan diterima | 7 hari kerja |
| Penilaian awal (valid/tidak, tingkat keparahan) | 14 hari kerja |
| Perbaikan atau rencana mitigasi | 30 hari kerja untuk temuan kritis/tinggi |

Bila laporan diterima, perbaikan dirilis di `main` beserta catatan dampaknya; pelapor
dikreditkan bila menghendaki. Bila ditolak, alasannya dijelaskan (mis. perilaku yang
memang di luar model ancaman — lihat daftar di bawah).

## Cakupan

Sesuai `docs/15-qa-security-checkpoint.md`, hal-hal berikut **dianggap di luar model
ancaman** dan laporannya akan dijawab sebagai bukan kerentanan:

- server dijalankan tanpa HTTPS dan tanpa reverse proxy di jaringan publik
  (lihat `docs/14-deploy.md` untuk pemasangan yang benar);
- akun contoh `db/seed.sql` beserta kata sandi contohnya masih aktif di server
  sungguhan — `db/seed.sql` sengaja tidak ikut ke image, dan kata sandi wajib diganti;
- `COOKIE_SECURE` tidak disetel padahal aplikasi dilayani lewat HTTPS;
- `TRUST_PROXY=1` disetel padahal port aplikasi terbuka langsung ke internet
  (header `X-Forwarded-For` lalu dapat dikarang klien).

Yang **termasuk** cakupan: otentikasi/otorisasi (termasuk RBAC per peran), CSRF,
injeksi SQL, XSS, path traversal pada pratinjau/unggah dokumen, kebocoran rahasia
(kunci API, token sesi) ke log atau halaman, dan integritas jejak audit.

## Ketergantungan pihak ketiga

`cargo audit` dijalankan pada setiap push (job `audit` di `.github/workflows/ci.yml`)
dan menggagalkan build bila ada advisory RUSTSEC level *warning* atau lebih tinggi.
Dependensi Python (`tools/requirements.txt`) diperiksa lewat pembaruan berkala; angka
versi di sana sengaja berupa batas bawah (`>=`) agar perbaikan keamanan ikut terpasang.
