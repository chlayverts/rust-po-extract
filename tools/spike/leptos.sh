#!/usr/bin/env bash
# Jalankan spike antarmuka Leptos/WASM (spike/leptos) tanpa menebak prasyaratnya.
#
#   bash tools/spike/leptos.sh            # periksa prasyarat lalu `trunk serve`
#   bash tools/spike/leptos.sh --pasang   # pasang target wasm32 + trunk lebih dulu
#   bash tools/spike/leptos.sh --cek      # hanya memeriksa, tidak menjalankan apa pun
#
# Spike ini BUKAN bagian workspace utama: `cargo build --workspace` di akar repo tidak
# menyentuhnya, jadi CI tidak membutuhkan toolchain wasm32. Rincian: spike/leptos/README.md.
set -euo pipefail

AKAR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SPIKE="$AKAR/spike/leptos"
MODE="jalan"

for arg in "$@"; do
  case "$arg" in
    --pasang) MODE="pasang" ;;
    --cek) MODE="cek" ;;
    -h|--help)
      sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "✘ argumen tidak dikenal: $arg" >&2
      exit 2
      ;;
  esac
done

ok() { printf '  ✔ %s\n' "$1"; }
gagal() { printf '  ✘ %s\n' "$1" >&2; }

echo "Spike Leptos/WASM — pemeriksaan prasyarat"
echo "----------------------------------------"

ADA_CARGO=1
if command -v cargo >/dev/null 2>&1; then
  ok "cargo $(cargo --version | awk '{print $2}')"
else
  gagal "cargo tidak ditemukan. Pasang Rust: https://rustup.rs (atau docs/00 §4)"
  ADA_CARGO=0
fi

if [ "$ADA_CARGO" = "1" ]; then
  # Target wasm hanya bisa diperiksa bila rustup tersedia.
  if command -v rustup >/dev/null 2>&1; then
    if rustup target list --installed 2>/dev/null | grep -qx wasm32-unknown-unknown; then
      ok "target wasm32-unknown-unknown terpasang"
    elif [ "$MODE" = "pasang" ]; then
      echo "  … memasang target wasm32-unknown-unknown"
      rustup target add wasm32-unknown-unknown
      ok "target wasm32-unknown-unknown terpasang"
    else
      gagal "target wasm32-unknown-unknown belum ada → rustup target add wasm32-unknown-unknown"
      ADA_CARGO=0
    fi
  else
    gagal "rustup tidak ditemukan; pasang Rust lewat rustup agar target wasm bisa ditambahkan"
    ADA_CARGO=0
  fi
fi

TRUNK=0
if command -v trunk >/dev/null 2>&1; then
  ok "trunk $(trunk --version 2>/dev/null | awk '{print $2}')"
  TRUNK=1
elif [ "$MODE" = "pasang" ] && [ "$ADA_CARGO" = "1" ]; then
  echo "  … memasang trunk (beberapa menit pada pemasangan pertama)"
  cargo install trunk --locked
  TRUNK=1
  ok "trunk terpasang"
else
  gagal "trunk belum ada → cargo install trunk --locked"
fi

# Server aplikasi harus hidup: spike mengambil data dari /api/pos lewat proxy.
if command -v curl >/dev/null 2>&1; then
  if curl -fsS --max-time 1 http://127.0.0.1:3000/healthz >/dev/null 2>&1; then
    ok "server aplikasi menjawab di http://127.0.0.1:3000"
  else
    {
      echo "  ! server aplikasi belum berjalan di :3000 — jalankan di terminal lain:"
      echo "      cargo run -p po-app -- serve"
      echo "    (pratinjau WASM akan tampil, tetapi datanya gagal dimuat tanpa server ini)"
    }
  fi
else
  echo "  ! curl tidak tersedia; lewati pemeriksaan server aplikasi"
fi

if [ "$MODE" = "cek" ]; then
  echo
  echo "Pemeriksaan selesai (--cek)."
  exit 0
fi

if [ "$ADA_CARGO" = "0" ] || [ "$TRUNK" = "0" ]; then
  echo
  echo "✘ prasyarat belum lengkap. Lihat tabel pemecahan masalah di spike/leptos/README.md §4."
  exit 1
fi

echo
echo "Menyalakan pratinjau di http://127.0.0.1:8080"
echo "  · masuk dulu di http://localhost:3000/login (tab yang sama)"
echo "  · hentikan dengan Ctrl+C"
echo
cd "$SPIKE"
exec trunk serve
