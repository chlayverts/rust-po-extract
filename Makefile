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
	@echo "    make setup-venv       dependensi Python di .venv (bila pip global ditolak)"
	@echo "    make build            cargo build --workspace"
	@echo "    make check            cargo check + clippy + fmt check"
	@echo ""
	@echo "  Dataset & database"
	@echo "    make dataset          bangun 200 dokumen PO sintetis (+ manifest, seed SQL)"
	@echo "    make dataset-verify   periksa aritmatika, kelengkapan, & aturan V1-V8"
	@echo "    make db               bangun db/app.db dari skema + seed (untuk verifikasi)"
	@echo "    make db-reset         hapus db/app.db (wajib sebelum 'make migrate' bila DB dibuat 'make db')"
	@echo "    make db-verify        periksa paritas skema + konsistensi isi database"
	@echo ""
	@echo "  Uji"
	@echo "    make test             cargo test --workspace"
	@echo "    make e2e              jalankan server lalu uji alur web end-to-end (curl)"
	@echo "    make test-core        hanya aturan bisnis (po-core)"
	@echo "    make verify-all       semua pemeriksaan tanpa toolchain Rust (+ kontrak API)"
	@echo "    make api-validate     validasi kontrak /api/* (OpenAPI) vs rute di router"
	@echo "    make coverage         cakupan uji (butuh cargo-llvm-cov)"
	@echo "    make deny             lisensi & sumber dependensi (butuh cargo-deny)"
	@echo "    make annotate-errors  uji alat peringkas galat cargo (dipakai CI)"
	@echo "    make deploy-verify    periksa Dockerfile, compose, .dockerignore, Caddyfile"
	@echo "    make dokumen          periksa pagar kode (\`\`\`) di seluruh dokumen Markdown"
	@echo "    make angka            periksa angka klaim dokumentasi (uji, job, crate, ambang cakupan)"
	@echo "    make web-preview      pratinjau logika web & PDF pratinjau (tanpa Rust)"
	@echo ""
	@echo "  Ekstraksi & evaluasi"
	@echo "    make doctor           periksa kesiapan lingkungan (Tesseract, Poppler, API key)"
	@echo "    make extract-demo     ekstraksi satu PO sintetis (mock, tanpa API key)"
	@echo "    make eval             evaluasi akurasi seluruh dataset (biner Rust)"
	@echo "    make eval-mock        baseline E0 dengan provider mock (tanpa API key)"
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
	@echo "    make d4-contoh        templat CSV SUS & waktu + kuesioner siap cetak"
	@echo "    make d4-sus           hitung skor SUS (butuh eval/d4/sus.csv)"
	@echo "    make d4-waktu         bandingkan waktu manual vs sistem (butuh eval/d4/waktu.csv)"
	@echo "    make d4-grafik        grafik F1 dari comparison.md (CSV + PNG bila ada matplotlib)"
	@echo "    make bab5             susun bahan BAB 4-5 dari keluaran eval (docs/bab5/)"
	@echo ""
	@echo "  Aplikasi"
	@echo "    make migrate          po-app migrate"
	@echo "    make seed             po-app seed (data contoh kecil)"
	@echo "    make seed-synthetic   po-app seed-synthetic (200 PO sintetis)"
	@echo "    make status           ringkasan PO per status"
	@echo "    make serve            jalankan server web (0.0.0.0:3000)"
	@echo "    make demo             siapkan demo sidang + nyalakan server (OCR/LLM mock)"
	@echo "    make demo-siapkan     siapkan demo tanpa menyalakan server"
	@echo "    make demo-bersihkan   hapus database demo (mulai dari nol)"
	@echo "    make user             buat akun admin (butuh PO_PASSWORD)"
	@echo "    make queue            ekstrak antrean unggahan (extract-queue)"
	@echo ""

# ---------------------------------------------------------------- setup
.PHONY: setup
setup: setup-py
	@if [ ! -f .env ]; then cp .env.example .env && echo "✔ .env dibuat dari .env.example"; else echo "• .env sudah ada"; fi
	@mkdir -p data/uploads
	@echo "✔ siap. Berikutnya: make dataset && make db"

# Dependensi Python saja (dipakai juga oleh CI). `make verify-all` memverifikasi dataset,
# dan dataset butuh Pillow + reportlab — tanpa ini CI gagal di `import PIL`.
.PHONY: setup-py
setup-py:
	python3 -m pip install -r tools/requirements.txt

# Python yang melihat matplotlib: `.venv/bin/python` bila ada, selain itu `python3`.
# Dua target membutuhkannya (`bab5`, `bab5-gambar`), dan keduanya harus memilih dengan
# cara yang sama — dulu hanya `bab5` yang memilih, sehingga `make bab5-gambar` gagal
# "No module named 'matplotlib'" pada mesin yang justru sudah menjalankan `make setup-venv`.
PY_MPL = $(shell if [ -x .venv/bin/python ] && .venv/bin/python -c "import matplotlib" 2>/dev/null; then echo .venv/bin/python; else echo python3; fi)

# Venv lokal. Dipakai bila `pip install` global ditolak (PEP 668: "externally managed
# environment"), yang kini lazim di Ubuntu/Debian/Fedora. `make bab5` sudah mencari
# `.venv/bin/python` lebih dulu, jadi grafik F1 tetap terbentuk setelah ini.
.PHONY: setup-venv
setup-venv:
	python3 -m venv .venv
	./.venv/bin/pip install -q -r tools/requirements.txt
	@echo "✔ venv siap. Aktifkan dengan: source .venv/bin/activate"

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

# Hapus database yang dibangun dari skema (jalur Python). Aplikasi memakai migrasi Rust;
# berkas hasil `make db` tidak punya `_sqlx_migrations`, sehingga `po-app migrate` akan
# mencoba menjalankan 0001 di atas tabel yang sudah ada dan gagal dengan pesan yang
# membingungkan. Target ini membuat jalan keluarnya satu perintah.
.PHONY: db-reset
db-reset:
	rm -f db/app.db db/app.db-wal db/app.db-shm
	@echo "✔ db/app.db dihapus. Jalankan 'make migrate' untuk membangunnya lewat migrasi Rust."

.PHONY: db-verify
db-verify:
	python3 tools/db/check_schema_parity.py
	# DB tidak disimpan di git; bangun sekali bila belum ada agar `make verify-all`
	# bisa dijalankan di checkout bersih (dan di CI) tanpa langkah manual.
	@if [ ! -s db/app.db ]; then python3 tools/db/init_sqlite.py; fi
	python3 tools/db/init_sqlite.py --verify-only

.PHONY: annotate-errors
annotate-errors:
	python3 tools/ci/annotate_errors.py --self-test

.PHONY: deploy-verify
deploy-verify:
	python3 tools/ci/cek_docker.py

# Dokumentasi juga bisa rusak tanpa satu pun tautan putus: pagar kode yang tidak ditutup
# atau bersarang membuat perintah berubah menjadi teks dan sebaliknya (persis yang terjadi
# di docs/14 pada PR #49, dan tidak ada alat yang menangkapnya saat itu).
.PHONY: dokumen
dokumen:
	python3 tools/ci/cek_pagar.py --self-test
	python3 tools/ci/cek_pagar.py

# Angka di dokumentasi juga bisa berbohong: "408 uji" di README dan "389 uji" di
# CONTRIBUTING pernah hidup berdampingan tanpa satu pun pemeriksaan berbunyi. Di CI,
# target ini menerima `LOG_UJI` sehingga jumlahnya diperiksa terhadap `cargo test`
# yang sesungguhnya; di laptop, fakta statisnya tetap diperiksa.
.PHONY: angka
angka:
	python3 tools/ci/cek_angka.py --self-test
	python3 tools/ci/cek_angka.py $(if $(LOG_UJI),--log '$(LOG_UJI)',)

# Janji "tidak ada unsafe di kode kita" hanya bertahan bila atributnya benar-benar dipasang di
# **setiap** akar crate (lib, main, bin/*). Atribut di lib.rs tidak melindungi biner, dan crate
# baru tidak mewarisi apa pun — karena itu diperiksa dari daftar `members` di Cargo.toml.
# Ground truth tidak di-commit (dokumen komersial), jadi target ini bukan check wajib: di
# checkout bersih ia hanya melapor "belum ada dokumen". Self-test-nya yang masuk verify-all.
.PHONY: eval-siap
eval-siap:
	python3 tools/eval/cek_ground_truth.py --self-test
	python3 tools/eval/cek_ground_truth.py

.PHONY: eval-kesepakatan
eval-kesepakatan:
	python3 tools/eval/cek_ground_truth.py --kesepakatan

.PHONY: atribut-crate
atribut-crate:
	python3 tools/ci/cek_atribut.py --self-test
	python3 tools/ci/cek_atribut.py

.PHONY: verify-all
verify-all: dataset-verify db-verify web-preview d4-test bab5-test demo-test annotate-errors deploy-verify dokumen angka atribut-crate eval-siap api-validate a11y-test kontras d4-cek-test pin sbom
	@echo ""
	@echo "✔ semua verifikasi lulus (tanpa memerlukan toolchain Rust)"

# ---------------------------------------------------------------- demo sidang
# Satu perintah untuk menyiapkan semuanya (database + akun + satu PO hasil ekstraksi).
# Rinciannya di tools/demo/sidang.sh; alur presentasinya di docs/12.
.PHONY: demo demo-siapkan demo-bersihkan
demo:
	bash tools/demo/sidang.sh

demo-siapkan:
	bash tools/demo/sidang.sh --siapkan

demo-bersihkan:
	bash tools/demo/sidang.sh --bersihkan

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

# Uji alur web sungguhan: server dijalankan, lalu login → unggah → ekstraksi →
# review → setujui dijalankan dengan curl. Memakai OCR/LLM mock (tanpa API key).
.PHONY: e2e
e2e:
	cargo build -p po-app --bin po-app
	bash tools/e2e/smoke.sh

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

# Kontras warna teks vs latar (WCAG AA 4,5:1) tanpa peramban — cepat, jalan sebelum PR.
.PHONY: kontras
kontras:
	python3 tools/ci/cek_kontras.py

# Rantai pasok CI: seluruh `uses:` wajib menunjuk commit SHA (kecuali yang didokumentasikan).
.PHONY: pin
pin:
	python3 tools/ci/cek_pin.py -v

# Kinerja inti domain: p50/p95/p99 per tahap; gagal bila p95 melewati anggaran.
.PHONY: perf
perf:
	cargo run --release -p po-core --bin perf -- --iterasi 2000 --json /tmp/perf-kinerja.json

# SBOM CycloneDX dari Cargo.lock (tanpa Rust, tanpa jaringan).
.PHONY: sbom
sbom:
	python3 tools/ci/sbom.py

# Kontrak JSON API: validitas spesifikasi + kecocokan dengan rute yang terpasang.
# Dijalankan juga oleh `make verify-all`, sehingga rute baru tidak bisa ditambahkan
# tanpa memperbarui `api/openapi.yaml`.
.PHONY: api-validate
api-validate:
	python3 tools/ci/cek_api.py -v

# Cakupan uji (butuh cargo-llvm-cov: cargo install cargo-llvm-cov).
.PHONY: coverage
coverage:
	cargo llvm-cov --workspace --summary-only

# Kebijakan lisensi & sumber dependensi (butuh cargo-deny: cargo install cargo-deny).
.PHONY: deny
deny:
	cargo deny check licenses bans sources

# Pratinjau logika web tanpa toolchain Rust (mirror Python).
.PHONY: web-preview
web-preview:
	python3 tools/web/preview_web.py

# ---------------------------------------------------------------- eksperimen (D2/E6)
# E1 — kualitas OCR. Butuh `tesseract` + `tesseract-ocr-ind` + `poppler-utils`.
# Yang dibandingkan adalah teks dari berkas asli, bukan teks sintetis.
PROMPT ?= v2
MODELS ?= gpt-4o-mini,gpt-4o

# Target ber-API-key gagal cepat dengan pesan yang menyebut variabelnya. Tanpa ini,
# percobaan berjalan dengan provider `mock` dan menghasilkan tabel yang tampak sah
# tetapi tidak mengukur apa pun — kesalahan yang mahal karena baru terlihat saat sidang.
# Skrip kecil (bukan `define` multiline: make tidak memperluas variabel multiline di
# posisi resep, dan hasilnya "missing separator" yang membingungkan).
define butuh_openai
	@if [ -z "$$OPENAI_API_KEY" ]; then \
		echo "✘ OPENAI_API_KEY belum diset — percobaan ini membandingkan prompt/model,"; \
		echo "  jadi tidak bermakna dengan provider mock."; \
		echo "  Tanpa API key, jalankan: make eval-mock atau make eval-preview"; \
		exit 1; \
	fi
endef

.PHONY: eval-mock
eval-mock:
	cargo run -p eval -- run --provider mock --out eval

.PHONY: eval-ocr
eval-ocr:
	cargo run -p eval -- compare --texts tesseract,tesseract-pre --prompt $(PROMPT) --out eval

.PHONY: eval-prompt
eval-prompt:
	$(butuh_openai)
	cargo run -p eval -- compare --provider openai --prompts v1,v2 --out eval

.PHONY: eval-model
eval-model:
	$(butuh_openai)
	cargo run -p eval -- compare --provider openai --models $(MODELS) --out eval

.PHONY: eval-input
eval-input:
	$(butuh_openai)
	cargo run -p eval -- compare --provider openai --inputs teks,gambar --model gpt-4o --out eval

.PHONY: eval-validate
eval-validate:
	$(butuh_openai)
	cargo run -p eval -- compare --provider openai --validate on,off --out eval

.PHONY: eval-calibrate
eval-calibrate:
	$(butuh_openai)
	cargo run -p eval -- calibrate --provider openai --out eval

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

# ---------------------------------------------------------------- D4 (pengguna)
# Angka D4 berasal dari manusia, jadi tidak ditempatkan di biner `eval`: alat ini membaca
# CSV yang diisi tangan lalu menghasilkan Markdown + grafik untuk BAB 5.
.PHONY: d4-contoh d4-sus d4-waktu d4-grafik d4-test d4-cek d4-cek-test
d4-contoh:
	python3 tools/eval/d4_pengguna.py contoh --out eval/d4

d4-sus:
	python3 tools/eval/d4_pengguna.py sus --input eval/d4/sus.csv --out eval/d4

d4-waktu:
	python3 tools/eval/d4_pengguna.py waktu --input eval/d4/waktu.csv --out eval/d4

d4-grafik:
	python3 tools/eval/d4_pengguna.py grafik --out eval/d4

d4-test:
	python3 tools/eval/d4_pengguna.py --self-test

# Periksa bentuk CSV SEBELUM dihitung: sel kosong, nilai di luar skala, PO tanpa pasangan.
d4-cek:
	python3 tools/eval/cek_d4.py

d4-cek-test:
	python3 tools/eval/cek_d4.py --self-test

# Bahan BAB 4-5. Dibangkitkan dari keluaran nyata `eval`, bukan diketik tangan:
# angka di skripsi harus bisa dilacak sampai metrics.csv/manifest.json-nya.
.PHONY: bab5 bab5-test
# Pratinjau Python dihasilkan lebih dulu (gratis, tanpa Rust) supaya dokumen selalu
# punya bahan latihan bertabel; hasil resmi dari biner `eval` tetap diutamakan bila ada.
bab5:
	@if [ -d data/synthetic/documents ]; then \
		python3 tools/eval/preview.py >/dev/null 2>&1 || true; \
	fi
	python3 tools/bab5/susun.py --out eval --dst docs/bab5
	@# Gambar BAB 5 hanya dibuat bila datanya ada. Tanpa data, langkah ini menolak
	@# dengan pesan — lebih baik tidak ada gambar daripada gambar tanpa sumber.
	@# Kegagalan di sini tidak boleh menggagalkan `make bab5`: dokumen tetap berguna
	@# tanpa gambar, dan matplotlib memang dependensi opsional (`make setup-py`,
	@# dipasang ke `.venv`). Bila tidak ada Python yang melihat matplotlib, gambar
	@# dilewati dengan pesan — bukan galat — supaya dokumen tetap terbentuk.
	@$(PY_MPL) -c "import matplotlib" 2>/dev/null \
	   || { echo "  (gambar dilewati: jalankan 'make setup-venv' atau 'make setup-py')"; exit 0; }
	@$(PY_MPL) tools/bab5/grafik.py || echo "  (gambar dilewati: lihat pesan di atas)"

bab5-test:
	python3 tools/bab5/susun.py --self-test
	python3 tools/bab5/grafik.py --self-test

# Gambar BAB 5 saja (g5-1, g5-2, g5-5) — tanpa membangkitkan ulang dokumen.
bab5-gambar:
	@$(PY_MPL) -c "import matplotlib" 2>/dev/null \
	   || { echo "✘ matplotlib tidak terpasang. Jalankan: make setup-venv"; exit 1; }
	$(PY_MPL) tools/bab5/grafik.py

# Uji bagian non-peramban dari alat tangkapan layar (parser id PO, daftar halaman).
# Pengambilan gambar sungguhan butuh Chromium, jadi hanya dijalankan di CI.
demo-test:
	python3 tools/demo/tangkapan_layar.py --self-test

# Aksesibilitas (axe-core). `a11y-test` tidak butuh peramban; `a11y` menyatakan server sendiri.
.PHONY: a11y a11y-test
a11y:
	python3 tools/demo/aksesibilitas.py

a11y-test:
	python3 tools/demo/aksesibilitas.py --self-test

.PHONY: eval-summary
eval-summary:
	cargo run -p eval -- experiments

# ---------------------------------------------------------------- antrean unggahan
.PHONY: queue
queue:
	cargo run -p po-app -- extract-queue --limit "$${LIMIT:-10}"
