#!/bin/sh
# Memulihkan cadangan `deploy/backup.sh` ke volume data.
#
# Skrip ini MENIMPA data. Karena itu ia menolak volume yang tidak kosong kecuali diberi
# `--paksa`, dan menghentikan layanan lebih dulu — memulihkan di bawah proses yang sedang
# berjalan menghasilkan database yang terlihat normal tetapi tidak konsisten.
#
# Pemakaian:
#     sh deploy/restore.sh backup/data-20261209T023000Z.tar.gz
#     sh deploy/restore.sh arsip.tar.gz --paksa     # volume sudah berisi data lama
#
# Cadangan yang belum pernah dipulihkan bukan cadangan, melainkan asumsi. Uji ini
# dijalankan setiap kali berkas deploy berubah (workflow `docker-image`): buat akun →
# cadangkan → hapus volume → pulihkan → akun harus ada lagi.
set -eu

GAMBAR="${GAMBAR:-alpine:3.20}"
proyek=$(docker compose config 2>/dev/null | awk '/^name:/{print $2; exit}' || true)
VOLUME="${VOLUME:-${proyek:-$(basename "$PWD")}_data}"

pesan() { printf '%s\n' "$*"; }
galat() { printf '✘ %s\n' "$*" >&2; exit 1; }

paksa=0
arsip=""
for a in "$@"; do
    case "$a" in
    --paksa) paksa=1 ;;
    -*) galat "argumen tidak dikenal: $a" ;;
    *) arsip="$a" ;;
    esac
done

if [ -z "$arsip" ]; then
    printf 'Pemakaian: %s <arsip.tar.gz> [--paksa]\n' "$0" >&2
    exit 2
fi
[ -f "$arsip" ] || galat "arsip '$arsip' tidak ditemukan"
command -v docker >/dev/null 2>&1 || galat "docker tidak ditemukan"
docker compose ps -q >/dev/null 2>&1 || galat "jalankan dari direktori yang berisi docker-compose.yml"

AKAR="$(cd "$(dirname "$arsip")" && pwd)"
NAMA="$(basename "$arsip")"

# Volume boleh belum ada (pemulihan ke mesin baru). Jangan membuatnya diam-diam berisi:
# `docker volume create` membuat volume kosong.
if ! docker volume inspect "$VOLUME" >/dev/null 2>&1; then
    pesan "ℹ volume '$VOLUME' belum ada — dibuat kosong"
    docker volume create "$VOLUME" >/dev/null
fi

isi=$(docker run --rm -v "$VOLUME":/data "$GAMBAR" sh -c 'ls -A /data 2>/dev/null | wc -l' | tr -d ' ')
if [ "${isi:-0}" -gt 0 ] && [ "$paksa" -eq 0 ]; then
    galat "volume '$VOLUME' tidak kosong ($isi entri). Pemulihan akan menimpanya — pakai --paksa bila itu memang yang diinginkan"
fi

hidupkan=""
pulihkan() {
    kode=$?
    trap - EXIT INT TERM
    if [ -n "$hidupkan" ]; then
        pesan "▶ menghidupkan kembali: $hidupkan"
        docker compose start $hidupkan >/dev/null 2>&1 \
            || pesan "⚠ gagal menghidupkan kembali — jalankan 'docker compose up -d'"
    fi
    exit "$kode"
}
trap pulihkan EXIT INT TERM

hidup=$(docker compose ps --format '{{.Service}} {{.State}}' | awk '$2 == "running" {print $1}' | tr '\n' ' ')
if [ -n "$hidup" ]; then
    pesan "⏸ menghentikan layanan: $hidup"
    docker compose stop $hidup >/dev/null
    hidupkan="$hidup"
fi

pesan "📥 memulihkan $NAMA → volume '$VOLUME'"
docker run --rm -v "$VOLUME":/data -v "$AKAR":/backup:ro "$GAMBAR" sh -c \
    "rm -rf /data/* /data/.[!.]* /data/..?* 2>/dev/null; tar xzf '/backup/$NAMA' -C /data"

docker run --rm -v "$VOLUME":/data:ro "$GAMBAR" sh -c 'test -f /data/app.db' \
    || galat "restore selesai tetapi /data/app.db tidak ada — arsip rusak atau salah volume"

pesan "✔ dipulihkan. Periksa dengan: docker compose exec app po-app status"
