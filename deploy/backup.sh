#!/bin/sh
# Cadangan aman-WAL untuk volume data `docker compose`.
#
# KENAPA BUKAN `cp /data/app.db` — dan kenapa ini pernah salah ditulis di README:
# database berjalan dalam mode WAL (`po-db::connect` memaksa `journal_mode=wal`). Commit
# terakhir bisa masih berada di `app.db-wal` dan belum masuk ke `app.db`. Menyalin berkas
# utama saja menghasilkan arsip yang **tampak** sehat, berhasil dibuka, dan tetap
# kehilangan transaksi terbaru — kegagalan paling mahal karena baru ketahuan saat arsip
# itu justru dibutuhkan.
#
# Karena itu urutannya: hentikan penulis (aplikasi menutup koneksi → SQLite men-checkpoint
# WAL), salin SELURUH volume, verifikasi isi arsip, hidupkan lagi. Trap memastikan layanan
# tetap hidup kembali walau penyalinan gagal di tengah jalan.
#
# Pemakaian (dari direktori berisi `docker-compose.yml`):
#     sh deploy/backup.sh
#     TUJUAN=/mnt/cadangan SIMPAN=14 sh deploy/backup.sh
#     VOLUME=nama_volume_lain sh deploy/backup.sh
#
# Jadwal harian (crontab host, 02:30):
#     30 2 * * * cd /srv/po-extract && sh deploy/backup.sh >> /var/log/po-backup.log 2>&1
set -eu

GAMBAR="${GAMBAR:-alpine:3.20}"
TUJUAN="${TUJUAN:-backup}"
SIMPAN="${SIMPAN:-7}"
# Nama volume mengikuti nama proyek compose (`name:` di docker-compose.yml, biasanya
# folder repo) + kunci volume `data`. Menebak dari `basename $PWD` saja bisa salah: di CI
# foldernya `rust-po-extract`, sedangkan proyeknya `po-extract`. Volume yang salah berarti
# cadangan kosong yang tetap terlihat berhasil.
proyek=$(docker compose config 2>/dev/null | awk '/^name:/{print $2; exit}' || true)
VOLUME="${VOLUME:-${proyek:-$(basename "$PWD")}_data}"

pesan() { printf '%s\n' "$*"; }
galat() { printf '✘ %s\n' "$*" >&2; exit 1; }

command -v docker >/dev/null 2>&1 || galat "docker tidak ditemukan — skrip ini dijalankan di host, bukan di dalam container"
docker compose ps -q >/dev/null 2>&1 || galat "jalankan dari direktori yang berisi docker-compose.yml"
docker volume inspect "$VOLUME" >/dev/null 2>&1 || galat "volume '$VOLUME' tidak ada. Lihat 'docker volume ls', lalu setel VOLUME=<nama>"

mkdir -p "$TUJUAN"
AKAR="$(cd "$TUJUAN" && pwd)"
NAMA="data-$(date -u +%Y%m%dT%H%M%SZ).tar.gz"

hidupkan=""
pulihkan() {
    kode=$?
    trap - EXIT INT TERM
    if [ -n "$hidupkan" ]; then
        pesan "▶ menghidupkan kembali: $hidupkan"
        # Sengaja tanpa `set -e`: kegagalan di sini tidak boleh menutupi kode keluar asli.
        docker compose start $hidupkan >/dev/null 2>&1 \
            || pesan "⚠ gagal menghidupkan kembali — jalankan 'docker compose up -d'"
    fi
    exit "$kode"
}
trap pulihkan EXIT INT TERM

hidup=$(docker compose ps --format '{{.Service}} {{.State}}' | awk '$2 == "running" {print $1}' | tr '\n' ' ')
if [ -n "$hidup" ]; then
    pesan "⏸ menghentikan penulis: $hidup"
    docker compose stop $hidup >/dev/null
    hidupkan="$hidup"
else
    pesan "ℹ tidak ada layanan berjalan — cadangan diambil dari volume yang diam"
fi

pesan "📦 menyalin seluruh volume '$VOLUME' → $TUJUAN/$NAMA"
docker run --rm -v "$VOLUME":/data:ro -v "$AKAR":/backup "$GAMBAR" \
    tar czf "/backup/$NAMA" -C /data .

# Arsip yang tidak bisa dibaca sama saja dengan tidak punya cadangan. Diperiksa sekarang,
# saat masih ada kesempatan mengulang — bukan saat data hilang.
isi=$(docker run --rm -v "$AKAR":/backup:ro "$GAMBAR" sh -c "tar tzf '/backup/$NAMA' | wc -l" | tr -d ' ')
docker run --rm -v "$AKAR":/backup:ro "$GAMBAR" sh -c "tar tzf '/backup/$NAMA'" \
    | grep -qx './app.db' || galat "arsip tidak memuat ./app.db — cadangan tidak dapat dipercaya"
[ "${isi:-0}" -ge 2 ] || galat "arsip hanya berisi $isi entri — curigai volume yang salah"

ukuran=$(du -h "$TUJUAN/$NAMA" | cut -f1)
pesan "✔ cadangan siap: $TUJUAN/$NAMA ($ukuran, $isi entri)"

if [ "$SIMPAN" -ge 1 ]; then
    jumlah=$(ls -1 "$TUJUAN"/data-*.tar.gz 2>/dev/null | wc -l | tr -d ' ')
    if [ "$jumlah" -gt "$SIMPAN" ]; then
        ls -1t "$TUJUAN"/data-*.tar.gz | tail -n +"$((SIMPAN + 1))" | while read -r lama; do
            rm -f "$lama"
            pesan "🗑  cadangan lama dihapus: $(basename "$lama") (menyimpan $SIMPAN terbaru)"
        done
    fi
fi

pesan "ℹ salinan ini berada di mesin yang sama dengan datanya. Untuk melindungi dari disk"
pesan "  mati, salin '$TUJUAN/' ke mesin/tempat lain (rsync, object storage, atau disk luar)."
