# Perintah pengembangan. Jalankan `make` untuk melihat daftar.
#
# Perintah Rust (build/test/migrate) memerlukan toolchain Rust di mesin Anda.
# Perintah Python (dataset/db) hanya memerlukan Python 3.10+.

SHELL := /bin/bash
DATABASE_URL ?= sqlite://db/app.db

.PHONY: help
help:
	@echo "Sistem Administrasi Pengadaan — perintah yang tersedia:"
	@echo ""
	@echo "  Setup"
	@echo "    make setup            pasang dependensi Python + buat .env dari contoh"
	@echo "    make build            cargo build --workspace"
	@echo "    make check            cargo check + clippy + fmt check"
	@echo ""
	@echo "  Dataset & database"
	@echo "    make dataset          bangun 54 dokumen PO sintetis (+ manifest, seed SQL)"
	@echo "    make dataset-verify   periksa aritmatika, kelengkapan, & aturan V1-V8"
	@echo "    make db               bangun db/app.db dari skema + seed"
	@echo "    make db-verify        periksa paritas skema + konsistensi isi database"
	@echo ""
	@echo "  Uji"
	@echo "    make test             cargo test --workspace"
	@echo "    make test-core        hanya aturan bisnis (po-core)"
	@echo "    make verify-all       dataset-verify + db-verify + web-preview (tanpa Rust)"
	@echo "    make web-preview      pratinjau logika web & PDF pratinjau (tanpa Rust)"
	@echo ""
	@echo "  Ekstraksi & evaluasi"
	@echo "    make doctor           periksa kesiapan lingkungan (Tesseract, Poppler, API key)"
	@echo "    make extract-demo     ekstraksi satu PO sintetis (mock, tanpa API key)"
	@echo "    make eval             evaluasi akurasi seluruh dataset (biner Rust)"
	@echo "    make eval-preview     pratinjau evaluasi (mirror Python, tanpa Rust)"
	@echo "    make eval-ocr         E1: Tesseract mentah vs +preprocessing (CER/WER)"
	@echo "    make eval-prompt      E2: prompt v1 vs v2 (butuh API key)"
	@echo "    make eval-model       E3: dua model (butuh API key)"
	@echo "    make eval-input       E4: teks vs multimodal langsung (butuh API key)"
	@echo "    make eval-validate    E5: validasi V1-V8 aktif vs dimatikan"
	@echo "    make eval-calibrate   E6: sapu ambang keyakinan (presisi auto-accept)"
	@echo "    make eval-robust      E6b: uji ketahanan berkas (tanpa API key)"
	@echo "    make eval-compare     bandingkan prompt v1 vs v2 (butuh API key)"
	@echo "    make eval-summary     ringkasan seluruh manifest percobaan"
	@echo ""
	@echo "  Aplikasi"
	@echo "    make migrate          po-app migrate"
	@echo "    make seed             po-app seed (data contoh kecil)"
	@echo "    make seed-synthetic   po-app seed-synthetic (54 PO sintetis)"
	@echo "    make status           ringkasan PO per status"
	@echo "    make serve            jalankan server web (0.0.0.0:3000)"
	@echo "    make user             buat akun admin (butuh PO_PASSWORD)"
	@echo "    make queue            ekstrak antrean unggahan (extract-queue)"
	@echo ""

# ---------------------------------------------------------------- setup
.PHONY: setup
setup:
	python3 -m pip install -r tools/requirements.txt
	@if [ ! -f .env ]; then cp .env.example .env && echo "✔ .env dibuat dari .env.example"; else echo "• .env sudah ada"; fi
	@mkdir -p data/uploads
	@echo "✔ siap. Berikutnya: make dataset && make db"

.PHONY: build
build:
	cargo build --workspace

.PHONY: check
check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo check --workspace

# ---------------------------------------------------------------- dataset
.PHONY: dataset
dataset:
	python3 tools/dataset/build.py

.PHONY: dataset-force
dataset-force:
	python3 tools/dataset/build.py --force

.PHONY: dataset-verify
dataset-verify:
	python3 tools/dataset/verify.py
	python3 tools/dataset/check_validation_rules.py

# ---------------------------------------------------------------- database
.PHONY: db
db:
	python3 tools/db/init_sqlite.py

.PHONY: db-verify
db-verify:
	python3 tools/db/check_schema_parity.py
	python3 tools/db/init_sqlite.py --verify-only

.PHONY: verify-all
verify-all: dataset-verify db-verify web-preview
	@echo ""
	@echo "✔ semua verifikasi lulus (tanpa memerlukan toolchain Rust)"

# ---------------------------------------------------------------- ekstraksi
.PHONY: doctor
doctor:
	cargo run -p po-app -- doctor

.PHONY: extract-demo
extract-demo:
	cargo run -p po-app -- extract data/synthetic/documents/PO-0001/source.pdf --dry-run --json

.PHONY: eval
eval:
	cargo run -p eval -- --dataset data/synthetic/documents --provider mock

.PHONY: eval-preview
eval-preview:
	python3 tools/eval/preview.py

# ---------------------------------------------------------------- uji
.PHONY: test
test:
	cargo test --workspace

.PHONY: test-core
test-core:
	cargo test -p po-core

# ---------------------------------------------------------------- aplikasi
.PHONY: migrate
migrate:
	cargo run -p po-app -- migrate

.PHONY: seed
seed:
	cargo run -p po-app -- seed

.PHONY: seed-synthetic
seed-synthetic:
	cargo run -p po-app -- seed-synthetic

.PHONY: status
status:
	cargo run -p po-app -- status

# ---------------------------------------------------------------- bersih
.PHONY: clean
clean:
	cargo clean
	rm -f db/app.db
	@echo "✔ dibersihkan (dataset di data/synthetic tidak dihapus)"

# ---------------------------------------------------------------- web
.PHONY: serve
serve:
	cargo run -p po-app -- serve

.PHONY: serve-local
serve-local:
	BIND_ADDR=127.0.0.1:8080 cargo run -p po-app -- serve

# Buat akun administrator. Kata sandi dibaca dari PO_PASSWORD, bukan argumen,
# agar tidak tersimpan di riwayat shell.
.PHONY: user
user:
	@if [ -z "$$PO_PASSWORD" ]; then \
		echo "✘ set PO_PASSWORD lebih dulu, contoh:"; \
		echo "  PO_PASSWORD='Rahasia123!' make user"; \
		exit 1; \
	fi
	PO_PASSWORD="$$PO_PASSWORD" cargo run -p po-app -- create-user \
		--email "$${EMAIL:-admin@pengadaan.local}" \
		--name "$${NAME:-Administrator}" \
		--role "$${ROLE:-admin}"

# Pratinjau logika web tanpa toolchain Rust (mirror Python).
.PHONY: web-preview
web-preview:
	python3 tools/web/preview_web.py

# ---------------------------------------------------------------- eksperimen (D2/E6)
# E1 — kualitas OCR. Butuh `tesseract` + `tesseract-ocr-ind` + `poppler-utils`.
# Yang dibandingkan adalah teks dari berkas asli, bukan teks sintetis.
PROMPT ?= v2
MODELS ?= gpt-4o-mini,gpt-4o

.PHONY: eval-ocr
eval-ocr:
	cargo run -p eval -- compare --ocr tesseract,tesseract-pre --prompt $(PROMPT) --out eval

.PHONY: eval-prompt
eval-prompt:
	cargo run -p eval -- compare --prompts v1,v2 --out eval

.PHONY: eval-model
eval-model:
	cargo run -p eval -- compare --models $(MODELS) --out eval

.PHONY: eval-input
eval-input:
	cargo run -p eval -- compare --input teks,gambar --out eval

.PHONY: eval-validate
eval-validate:
	cargo run -p eval -- compare --validate on,off --out eval

.PHONY: eval-calibrate
eval-calibrate:
	cargo run -p eval -- calibrate --out eval

.PHONY: eval-robust
eval-robust:
	cargo run -p eval -- robustness

.PHONY: eval-compare
eval-compare:
	@if [ -z "$$OPENAI_API_KEY" ]; then \
		echo "✘ OPENAI_API_KEY belum diset."; \
		echo "  E2/E3 membandingkan prompt & model, jadi butuh provider sungguhan."; \
		echo "  Tanpa API key, jalankan: make eval-preview"; \
		exit 1; \
	fi
	cargo run -p eval -- compare --provider openai --prompts "$${PROMPTS:-v1,v2}"

.PHONY: eval-summary
eval-summary:
	cargo run -p eval -- experiments

# ---------------------------------------------------------------- antrean unggahan
.PHONY: queue
queue:
	cargo run -p po-app -- extract-queue --limit "$${LIMIT:-10}"
