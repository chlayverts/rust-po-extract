#!/usr/bin/env bash
# Paket demo sidang — **satu perintah, tanpa internet**.
#
# Tujuan: saat sidang, tidak ada waktu untuk mengetik enam perintah sambil menjelaskan.
# Skrip ini menyiapkan semuanya lebih dulu (database contoh, akun, satu PO hasil
# ekstraksi), lalu menyalakan server. Semua memakai OCR/LLM `mock`, jadi tidak butuh
# API key maupun jaringan.
#
# Pemakaian:
#   bash tools/demo/sidang.sh            # siapkan + jalankan server
#   bash tools/demo/sidang.sh --siapkan  # hanya menyiapkan (tanpa menjalankan server)
#   bash tools/demo/sidang.sh --bersihkan  # hapus database demo (mulai dari nol)
#
# Setelah server hidup, buka http://localhost:3000 dan masuk dengan akun yang dicetak
# di akhir skrip.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT" || exit 1

APP="target/debug/po-app"
DB_DIR="demo"
DB="$DB_DIR/demo.db"
UPLOADS="$DB_DIR/uploads"

# Kata sandi demo: jelas bukan rahasia, hanya untuk sesi sidang di laptop sendiri.
EMAIL="admin@pengadaan.local"
SANDI="${PO_PASSWORD:-demo-sidang-2026}"

export DATABASE_URL="sqlite://$DB"
export UPLOAD_DIR="$UPLOADS"
export OCR_ENGINE="${OCR_ENGINE:-mock}"
export LLM_PROVIDER="${LLM_PROVIDER:-mock}"
export LLM_MODEL="${LLM_MODEL:-mock-demo}"
export BIND_ADDR="${BIND_ADDR:-0.0.0.0:3000}"
export RUST_LOG="${RUST_LOG:-info}"

langkah=0
ok()    { langkah=$((langkah+1)); printf '  ✔ %d. %s\n' "$langkah" "$1"; }
gagal() { langkah=$((langkah+1)); printf '  ✘ %d. %s\n' "$langkah" "$1"; KODE=1; }
KODE=0

if [ "${1:-}" = "--bersihkan" ]; then
  rm -rf "$DB_DIR"
  echo "✔ database demo dihapus ($DB_DIR). Jalankan tanpa --bersihkan untuk menyiapkan ulang."
  exit 0
fi

printf '▶ Menyiapkan demo sidang (OCR/LLM mock, tanpa internet)\n\n'

# --- 1. Biner ---------------------------------------------------------------
if [ ! -x "$APP" ]; then
  echo "  … biner belum ada, membangun (sekali saja, ~2 menit)"
  if cargo build -p po-app --bin po-app; then
    ok "biner dibangun"
  else
    gagal "gagal membangun po-app — jalankan 'cargo build -p po-app --bin po-app' manual"
    exit 1
  fi
else
  ok "biner tersedia ($APP)"
fi

# --- 2. Dataset -------------------------------------------------------------
if [ ! -f "data/synthetic/manifest.json" ]; then
  echo "  … membangun dataset sintetis"
  if python3 tools/dataset/build.py >/dev/null 2>&1; then
    ok "dataset sintetis siap"
  else
    gagal "dataset gagal dibangun (butuh Pillow + reportlab: make setup-py)"
  fi
else
  ok "dataset sintetis sudah ada"
fi

# --- 3. Database baru -------------------------------------------------------
mkdir -p "$DB_DIR" "$UPLOADS"

# Mulai dari nol bila file lama ada: demo yang menumpuk data lama membingungkan
# (angka dasbor tidak cocok dengan cerita yang disampaikan).
if [ -f "$DB" ]; then
  rm -f "$DB" "$DB-shm" "$DB-wal"
fi

if "$APP" migrate >/dev/null 2>&1; then ok "skema dibuat"; else gagal "migrate gagal"; fi
if "$APP" seed >/dev/null 2>&1; then ok "data contoh dimuat"; else gagal "seed gagal"; fi

# --- 4. Akun ----------------------------------------------------------------
if "$APP" create-user --email "$EMAIL" --name "Administrator" --role admin \
     --password "$SANDI" >/dev/null 2>&1; then
  ok "akun admin dibuat"
else
  gagal "create-user gagal (mungkin email sudah ada)"
fi

# --- 5. Satu PO melewati pipeline penuh ------------------------------------
# Unggah lewat HTTP seperti operator sungguhan, bukan menyisipkan baris database.
# Server sementara dinyalakan di port lain agar tidak bentrok dengan server demo.
TMP_BIND="127.0.0.1:3099"
BIND_ADDR="$TMP_BIND" "$APP" serve > /tmp/demo-pra.log 2>&1 &
PRA_PID=$!
trap 'kill "$PRA_PID" 2>/dev/null; wait "$PRA_PID" 2>/dev/null' EXIT

hidup=0
for _ in $(seq 1 40); do
  if curl -fsS --max-time 1 "http://$TMP_BIND/healthz" >/dev/null 2>&1; then hidup=1; break; fi
  sleep 0.5
done

if [ "$hidup" = 1 ]; then
  ok "server sementara hidup ($TMP_BIND)"
  PDF="data/synthetic/documents/PO-0001/source.pdf"
  if [ -f "$PDF" ]; then
    JAR=/tmp/demo-jar.txt
    curl -s -o /dev/null -c "$JAR" \
      -d "email=$EMAIL&password=$SANDI&next=%2Fpo" "http://$TMP_BIND/login"
    kode=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" \
      -F "file=@$PDF;type=application/pdf" "http://$TMP_BIND/upload" || echo 000)
    if [ "$kode" = "201" ]; then ok "dokumen contoh diunggah (HTTP 201)"; else gagal "unggah dokumen contoh (HTTP $kode)"; fi
  else
    gagal "berkas contoh tidak ada: $PDF"
  fi
else
  gagal "server sementara tidak hidup — lihat /tmp/demo-pra.log"
fi

kill "$PRA_PID" 2>/dev/null; wait "$PRA_PID" 2>/dev/null
trap - EXIT

if "$APP" extract-queue > /tmp/demo-ekstrak.log 2>&1; then
  ok "antrean diekstraksi (OCR mock + LLM mock)"
else
  gagal "extract-queue gagal — lihat /tmp/demo-ekstrak.log"
fi

# --- 6. Ringkasan isi database ---------------------------------------------
printf '\n▶ Isi database demo\n'
if "$APP" status; then :; else printf '  (status tidak dapat dicetak)\n'; fi

printf '\n'
if [ "$KODE" -ne 0 ]; then
  printf '✘ persiapan demo punya masalah (lihat tanda ✘ di atas).\n'
  printf '  Coba: rm -rf %s && bash tools/demo/sidang.sh\n' "$DB_DIR"
  exit 1
fi

printf '✔ demo siap. Akun: %s / %s\n' "$EMAIL" "$SANDI"
printf '  Data: %s (hapus dengan --bersihkan)\n' "$DB"

if [ "${1:-}" = "--siapkan" ]; then
  printf '\nJalankan server dengan:\n  bash tools/demo/sidang.sh\n'
  exit 0
fi

printf '\n▶ Menyalakan server di http://localhost:3000 (Ctrl+C untuk berhenti)\n'
printf '  Dasbor : http://localhost:3000/\n'
printf '  Unggah : http://localhost:3000/upload\n'
printf '  Daftar : http://localhost:3000/po\n\n'
exec "$APP" serve
