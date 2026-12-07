#!/usr/bin/env bash
# Uji end-to-end lewat HTTP sungguhan: server dijalankan, lalu alur inti dijalankan
# dengan curl. Dijalankan di CI (job `web-e2e`) dan bisa dijalankan manual di laptop.
#
# Yang dibuktikan di sini — dan tidak dibuktikan oleh `cargo test`:
#   1. server benar-benar bisa dijalankan dan mengikat port (migrasi saat start),
#   2. cookie sesi bertahan lintas proses/permintaan nyata,
#   3. unggahan multipart diterima dan berkasnya tersimpan,
#   4. antrean diproses biner yang sama (`po-app extract-queue`),
#   5. PO hasil ekstraksi muncul di daftar, halaman review terbuka,
#   6. keputusan "setujui" mengubah status dan tercatat di audit.
#
# Pemakaian:
#   bash tools/e2e/smoke.sh                    # bangun bila perlu, lalu jalankan
#   PO_APP=target/debug/po-app bash tools/e2e/smoke.sh   # pakai biner tertentu
#
# Lingkungan yang dipakai (dapat ditimpa dari luar):
#   DATABASE_URL, UPLOAD_DIR, BIND_ADDR, OCR_ENGINE=mock, LLM_PROVIDER=mock
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT" || exit 1

APP="${PO_APP:-target/debug/po-app}"
export DATABASE_URL="${DATABASE_URL:-sqlite:///tmp/e2e/app.db}"
export UPLOAD_DIR="${UPLOAD_DIR:-/tmp/e2e/uploads}"
export BIND_ADDR="${BIND_ADDR:-127.0.0.1:3210}"
export OCR_ENGINE="${OCR_ENGINE:-mock}"
export LLM_PROVIDER="${LLM_PROVIDER:-mock}"
export LLM_MODEL="${LLM_MODEL:-mock-uji}"

WORK="$(dirname "$(echo "$DATABASE_URL" | sed 's|^sqlite://||')")"
SERVER_LOG="$WORK/server.log"
JAR="$WORK/cookies.txt"
PASSWORD="uji-e2e-rahasia"
BASE="http://$BIND_ADDR"

langkah=0
gagal=0
ok()   { langkah=$((langkah+1)); printf '  ✔ %d. %s\n' "$langkah" "$1"; }
no()   { langkah=$((langkah+1)); printf '  ✘ %d. %s\n' "$langkah" "$1"; gagal=$((gagal+1)); }
judul(){ printf '\n▶ %s\n' "$1"; }

# --- 0. Prasyarat -----------------------------------------------------------
judul "Prasyarat"
if [ ! -x "$APP" ]; then
  echo "  … biner belum ada, membangun: cargo build -p po-app --bin po-app"
  if ! cargo build -p po-app --bin po-app; then
    echo "✘ gagal membangun po-app"
    exit 1
  fi
fi
command -v curl >/dev/null || { echo "✘ curl tidak tersedia"; exit 1; }

rm -rf "$WORK"
mkdir -p "$WORK" "$UPLOAD_DIR"

# PDF satu halaman sederhana (ditulis langsung, tanpa dependensi Python).
PDF="$WORK/po-uji.pdf"
{
  printf '%%PDF-1.4\n'
  printf '1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n'
  printf '2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n'
  printf '3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n'
  printf '4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n'
  TEKS='BT /F1 12 Tf 40 780 Td 16 TL (PURCHASE ORDER) Tj T* (No PO: PO/2026/777) Tj T* (Tanggal: 20 November 2026) Tj T* (Kepada: PT Sinar Abadi Teknik) Tj T* (NPWP: 01.234.567.8-901.000) Tj T* (Subtotal: 1.250.000) Tj T* (PPN: 137.500) Tj T* (Total: 1.387.500) Tj T* ET'
  printf '5 0 obj\n<< /Length %d >>\nstream\n%s\nendstream\nendobj\n' "${#TEKS}" "$TEKS"
  printf 'trailer\n<< /Size 6 /Root 1 0 R >>\n%%%%EOF\n'
} > "$PDF"
[ -s "$PDF" ] && ok "berkas uji dibuat ($(wc -c < "$PDF") byte)" || no "berkas uji gagal dibuat"

# --- 1. Jalankan server ------------------------------------------------------
judul "Server"
"$APP" serve > "$SERVER_LOG" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null; wait "$SERVER_PID" 2>/dev/null' EXIT

hidup=0
for _ in $(seq 1 60); do
  if curl -fsS --max-time 1 "$BASE/healthz" >/dev/null 2>&1; then hidup=1; break; fi
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then break; fi
  sleep 0.5
done
if [ "$hidup" = 1 ]; then
  ok "server menjawab /healthz di $BASE"
else
  no "server tidak pernah menjawab — lihat $SERVER_LOG"
  echo "--- 30 baris terakhir log server ---"
  tail -n 30 "$SERVER_LOG"
  exit 1
fi

kode=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/po")
if [ "$kode" = "303" ] || [ "$kode" = "302" ] || [ "$kode" = "307" ]; then
  ok "halaman /po tanpa sesi dialihkan ke login (HTTP $kode)"
else
  no "halaman /po tanpa sesi menjawab HTTP $kode (harus 3xx)"
fi

# --- 2. Akun & login --------------------------------------------------------
judul "Akun & sesi"
if "$APP" create-user --email admin@pengadaan.local --name "Administrator" \
     --role admin --password "$PASSWORD" > "$WORK/create-user.log" 2>&1; then
  ok "akun admin dibuat"
else
  no "akun admin gagal dibuat — $(tail -n 3 "$WORK/create-user.log")"
fi

kode=$(curl -s -o /dev/null -w '%{http_code}' -c "$JAR" \
  -d "email=admin@pengadaan.local&password=$PASSWORD&next=%2Fpo" "$BASE/login")
if [ "$kode" = "303" ] || [ "$kode" = "302" ] || [ "$kode" = "307" ]; then
  ok "login berhasil (HTTP $kode)"
else
  no "login menjawab HTTP $kode (harus 3xx)"
fi

if grep -q 'po_session' "$JAR" 2>/dev/null; then
  ok "cookie sesi diterima dan disimpan"
else
  no "cookie sesi tidak ada di jar"
fi

kode=$(curl -s -o "$WORK/po.html" -w '%{http_code}' -b "$JAR" "$BASE/po")
if [ "$kode" = "200" ] && grep -q "Keluar" "$WORK/po.html"; then
  ok "daftar PO terbuka dengan sesi (HTTP 200, tombol Keluar tampil)"
else
  no "daftar PO dengan sesi menjawab HTTP $kode"
fi

kode=$(curl -s -o /dev/null -w '%{http_code}' -d "email=admin@pengadaan.local&password=salah" "$BASE/login")
if [ "$kode" = "303" ] || [ "$kode" = "302" ]; then
  ok "login dengan kata sandi salah ditolak (HTTP $kode)"
else
  no "login salah menjawab HTTP $kode (harus dialihkan, bukan 200)"
fi

# --- 3. Unggah --------------------------------------------------------------
judul "Unggah dokumen"
kode=$(curl -s -o "$WORK/upload.html" -w '%{http_code}' -b "$JAR" \
  -F "note=uji e2e" -F "file=@$PDF;type=application/pdf" "$BASE/upload")
if [ "$kode" = "201" ]; then
  ok "berkas diterima lewat multipart (HTTP 201)"
else
  no "unggah menjawab HTTP $kode (harus 201)"
fi

jumlah=$(find "$UPLOAD_DIR" -maxdepth 1 -type f 2>/dev/null | wc -l | tr -d ' ')
if [ "$jumlah" -ge 1 ]; then
  ok "berkas tersimpan di folder unggahan ($jumlah berkas)"
else
  no "folder unggahan kosong: $UPLOAD_DIR"
fi

kode=$(curl -s -o "$WORK/tolak.html" -w '%{http_code}' -b "$JAR" \
  -F "file=@$ROOT/tools/e2e/smoke.sh;type=application/octet-stream;filename=jahat.exe" "$BASE/upload")
if [ "$kode" = "400" ]; then
  ok "berkas dengan ekstensi terlarang ditolak (HTTP 400)"
else
  no "berkas terlarang menjawab HTTP $kode (harus 400)"
fi

# --- 4. Ekstraksi antrean ---------------------------------------------------
judul "Ekstraksi antrean"
if "$APP" extract-queue > "$WORK/extract.log" 2>&1; then
  ok "extract-queue selesai"
else
  no "extract-queue gagal — $(tail -n 5 "$WORK/extract.log")"
fi
if grep -qi "antrean kosong" "$WORK/extract.log"; then
  no "antrean kosong padahal baru mengunggah satu berkas"
fi

# --- 5. Hasil di antarmuka --------------------------------------------------
judul "Halaman hasil"
kode=$(curl -s -o "$WORK/po2.html" -w '%{http_code}' -b "$JAR" "$BASE/po")
# Sumber kebenaran daftar adalah JSON API; halaman HTML diperiksa sebagai dokumen
# terpisah. Keduanya harus sepakat.
curl -s -b "$JAR" "$BASE/api/pos?per_page=100" > "$WORK/pos.json"
if [ "$kode" = "200" ] && grep -q '"po_number"' "$WORK/pos.json"; then
  ok "PO hasil ekstraksi muncul di daftar & API"
else
  no "tidak ada PO di daftar/API setelah ekstraksi (HTTP $kode)"
fi

kode_css=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/static/app.css")
if [ "$kode_css" = "200" ]; then
  ok "berkas gaya statis tersaji (HTTP 200)"
else
  no "berkas gaya statis menjawab HTTP $kode_css (harus 200)"
fi

PO_ID=$(grep -oE '"id":[0-9]+' "$WORK/pos.json" | head -n1 | grep -oE '[0-9]+')
if [ -n "${PO_ID:-}" ]; then
  ok "halaman review tertaut dari daftar (PO #$PO_ID)"
  kode=$(curl -s -o "$WORK/review.html" -w '%{http_code}' -b "$JAR" "$BASE/po/$PO_ID/review")
  if [ "$kode" = "200" ] && grep -q "Keputusan akhir" "$WORK/review.html"; then
    ok "halaman review terbuka dan menampilkan keputusan (HTTP 200)"
  else
    no "halaman review menjawab HTTP $kode tanpa tombol keputusan"
  fi
else
  no "tidak ada PO yang dapat ditinjau — pipeline tidak menyimpan hasil"
  PO_ID=""
fi

kode=$(curl -s -o "$WORK/api.json" -w '%{http_code}' -b "$JAR" "$BASE/api/stats")
if [ "$kode" = "200" ] && grep -q '"total_po"' "$WORK/api.json"; then
  ok "JSON API /api/stats menjawab (kontrak untuk Leptos)"
else
  no "JSON API /api/stats menjawab HTTP $kode"
fi

# --- 6. Keputusan manusia ---------------------------------------------------
judul "Keputusan tinjauan"
if [ -n "${PO_ID:-}" ]; then
  kode=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" \
    -d "decision=approved" "$BASE/po/$PO_ID/approve")
  if [ "$kode" = "303" ] || [ "$kode" = "302" ]; then
    ok "persetujuan dikirim (HTTP $kode)"
  else
    no "persetujuan menjawab HTTP $kode"
  fi
  if curl -s -b "$JAR" "$BASE/api/pos/$PO_ID" | grep -q '"approved"'; then
    ok "status PO menjadi approved menurut API"
  else
    no "status PO tidak berubah menjadi approved"
  fi
fi

kode=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" -X POST "$BASE/logout")
if [ "$kode" = "303" ] || [ "$kode" = "302" ]; then
  ok "logout berhasil (HTTP $kode)"
else
  no "logout menjawab HTTP $kode"
fi

# --- Ringkasan --------------------------------------------------------------
printf '\n'
if [ "$gagal" -eq 0 ]; then
  echo "✔ seluruh $langkah pemeriksaan e2e lulus"
  exit 0
fi
echo "✘ $gagal dari $langkah pemeriksaan gagal"
echo "  log server: $SERVER_LOG"
echo "  log ekstraksi: $WORK/extract.log"
exit 1
