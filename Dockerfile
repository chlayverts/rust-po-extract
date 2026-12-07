# syntax=docker/dockerfile:1

# =============================================================================
# Image produksi `po-app`.
#
# Dua tahap:
#   1. builder  — toolchain Rust + pustaka dev Tesseract, menghasilkan biner release.
#   2. runtime  — Debian slim + Poppler + Tesseract (beserta ind.traineddata).
#
# Yang **tidak** ikut ke image, dengan sengaja:
#   - `db/seed.sql` (akun contoh dengan kata sandi placeholder) — jangan pernah ada
#     di server publik. Akun dibuat dengan `po-app create-user`.
#   - `data/synthetic`, `docs`, `tools`, `eval` keluaran — bukan kebutuhan runtime.
#   - toolchain Rust — image akhir tidak perlu kompilator.
#
# Image ini diasumsikan dijalankan di belakang reverse proxy (Caddy/Nginx) yang
# menangani TLS; lihat `deploy/Caddyfile` dan `docs/14-deploy.md`.
# =============================================================================

ARG RUST_IMAGE=rust:slim-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

# ------------------------------------------------------------------ builder
FROM ${RUST_IMAGE} AS builder

# 1 = OCR sungguhan (default produksi). 0 = biner lebih kecil tanpa Tesseract; hanya
# masuk akal untuk demo dengan `OCR_ENGINE=mock`, karena `OCR_ENGINE=tesseract` pada
# biner tanpa fitur itu membuat proses gagal start dengan pesan yang jelas.
ARG WITH_TESSERACT=1

# `pkg-config` dipakai sqlx/leptess untuk menemukan pustaka. `libtesseract-dev`,
# `libleptonica-dev`, dan `libclang-dev` hanya dibutuhkan bila fitur tesseract aktif
# (bindgen membaca header C saat build).
RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends pkg-config; \
    if [ "$WITH_TESSERACT" = "1" ]; then \
        apt-get install -y --no-install-recommends \
            libtesseract-dev libleptonica-dev libclang-dev; \
    fi; \
    rm -rf /var/lib/apt/lists/*

WORKDIR /src

# Manifest, lockfile, dan seluruh crate. `db/schema.sql` ikut karena build script
# `po-app` memeriksanya saat kompilasi; tanpa berkas itu build hanya memberi peringatan
# (dan kehilangan pemeriksaan yang memang sengaja dipasang).
#
# `rust-toolchain.toml` sengaja TIDAK disalin: image resmi sudah membawa satu toolchain
# stabil tertentu, sedangkan berkas itu akan memaksa rustup mengunduh channel `stable`
# (versi mengambang) beserta rustfmt/clippy yang tidak dipakai build.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY eval ./eval
COPY migrations ./migrations
COPY db/schema.sql ./db/schema.sql

# `--locked`: versi dependensi mengikuti `Cargo.lock`. Bila lock perlu diubah, build
# gagal — bukan diam-diam mengambil versi baru yang belum pernah diuji. Tanpa ini, dua
# build dari commit yang sama bisa menghasilkan biner berbeda.
RUN set -eux; \
    if [ "$WITH_TESSERACT" = "1" ]; then \
        cargo build --release --locked -p po-app --bin po-app --features tesseract; \
    else \
        cargo build --release --locked -p po-app --bin po-app; \
    fi

# ------------------------------------------------------------------ runtime
FROM ${RUNTIME_IMAGE} AS runtime

# Poppler  : `pdftotext` (text layer PDF digital), `pdfinfo`, `pdftoppm` (rasterisasi
#            PDF hasil scan). Tanpa ini, unggahan PDF gagal diproses.
# Tesseract: OCR sungguhan. Paket `tesseract-ocr` membawa `eng.traineddata`;
#            `tesseract-ocr-ind` menambah bahasa Indonesia.
# curl     : hanya untuk HEALTHCHECK.
RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        poppler-utils \
        tesseract-ocr \
        tesseract-ocr-ind; \
    rm -rf /var/lib/apt/lists/*

# Lokasi tessdata berbeda antar versi distro (`.../5/tessdata`). Cari sekali di sini dan
# buat symlink tetap, lalu verifikasi isinya — agar "OCR tidak menemukan bahasa" tidak
# baru ketahuan saat dokumen pertama diunggah.
RUN set -eux; \
    dir="$(ls -d /usr/share/tesseract-ocr/*/tessdata | head -n1)"; \
    test -f "$dir/ind.traineddata"; \
    test -f "$dir/eng.traineddata"; \
    ln -s "$dir" /opt/tessdata

# User non-root. UID tetap supaya berkas di volume mudah diaudit.
RUN groupadd --system --gid 10001 poapp \
    && useradd --system --uid 10001 --gid poapp --home-dir /app --shell /usr/sbin/nologin poapp

WORKDIR /app

COPY --from=builder /src/target/release/po-app /usr/local/bin/po-app

# Tiga aset yang dibaca relatif terhadap direktori kerja (`WORKDIR /app`):
#   prompts/            → template prompt LLM (`po-app extract`, `extract-queue`)
#   templates/blank.pdf → rangka PDF untuk pratinjau dokumen JPEG
#   static/             → CSS/JS, dijangkau lewat STATIC_DIR di bawah
COPY prompts ./prompts
COPY templates ./templates
COPY crates/po-app/static ./static

# `/data` menyimpan database SQLite dan berkas unggahan. Folder dibuat dan dimiliki
# `poapp` di dalam image, sehingga named volume yang baru dibuat mewarisi kepemilikan
# itu — kalau tidak, container non-root tidak bisa menulis dan unggahan gagal 500.
RUN mkdir -p /data/uploads && chown -R poapp:poapp /data /app

ENV STATIC_DIR=/app/static \
    DATABASE_URL=sqlite:///data/app.db \
    UPLOAD_DIR=/data/uploads \
    BIND_ADDR=0.0.0.0:3000 \
    OCR_ENGINE=tesseract \
    TESSDATA_PREFIX=/opt/tessdata \
    LLM_PROVIDER=mock \
    LLM_MODEL=gpt-4o-mini \
    RUST_LOG=info,po_app=info,po_db=info

# Tanpa volume, setiap redeploy menghapus semua PO dan berkas unggahan.
VOLUME ["/data"]

EXPOSE 3000

USER poapp

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS http://127.0.0.1:3000/healthz >/dev/null || exit 1

# `ENTRYPOINT` tetap `po-app` supaya subperintah lain bisa dipanggil tanpa mengulang
# nama biner: `docker compose run --rm app migrate`, `... app doctor`, `... app create-user`.
ENTRYPOINT ["po-app"]
CMD ["serve"]
