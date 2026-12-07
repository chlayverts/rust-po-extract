# 08 — Pipeline Ekstraksi & Evaluasi (Fase B)

Dokumen ini menjelaskan bagian yang sudah jadi pada Fase B: `po-ocr`, `po-llm`, pipeline,
perintah `po-app extract` / `doctor`, dan biner `eval`. Semuanya bisa dijalankan **tanpa
API key dan tanpa Tesseract** (mode mock), dan bisa dijalankan dengan keduanya bila tersedia.

---

## 1. Peta Crate

```
crates/po-core   domain: normalisasi, V1–V8, confidence            (tanpa I/O)
crates/po-ocr    OcrEngine: Tesseract (fitur opsional) + Mock
                 pdf: text layer → langsung, scan → rasterisasi
crates/po-llm    LlmProvider: OpenAI / Groq / Gemini / Mock
                 prompt: memuat & merender template dari prompts/
crates/po-db     repository (job, field, audit, PO)
crates/po-app    pipeline + CLI (extract, doctor, migrate, seed, ...)
eval             biner pengukuran akurasi per field
```

Aturan dependensi tetap: `po-core` tidak bergantung pada crate lain di workspace dan tidak
melakukan I/O.

---

## 2. Alur `po-app extract`

```text
berkas (PDF/JPG/PNG)
   │
   ├─ PDF dengan text layer? ── ya ─→ teks langsung (keyakinan 1.0, TANPA OCR)
   │                               └ alasan: PDF digital sudah sempurna; meng-OCR-nya
   │                                 hanya menambah kesalahan
   ├─ PDF hasil scan ─→ pdftoppm 300 dpi ─→ PNG per halaman ─→ OCR
   └─ gambar ─→ OCR
   │
   ├─ teks < 40 karakter → job `failed` ("dokumen buram/terpotong"), berhenti
   │                       (tidak diteruskan ke LLM: model akan mengarang)
   ▼
LLM (temperature 0, JSON mode, prompt dari prompts/extract_v*.md)
   │
   ▼
po-core: parse → normalisasi → V1–V8 → skor per field
   │
   ├─ ada temuan kritis      → needs_review
   ├─ skor ≥ 0.85            → auto_accepted → simpan PO + item
   └─ selain itu             → needs_review
```

Status job yang mungkin: `queued → ocr → extracting → validating →` salah satu dari
`auto_accepted` / `needs_review` / `failed`.

Status **PO** yang ditulis pipeline hanya `auto_accepted` (PO baru yang lolos ambang) atau
`needs_review`; nilai `draft`/`extracted` adalah status awal/antara. `approved` dan
`rejected` **hanya** berasal dari tindakan manusia di halaman review (`docs/09` §4.4). Setiap perpindahan dicatat di
`extraction_jobs`, termasuk `raw_ocr_text` dan `raw_llm_output` — tanpa keduanya, hasil
tidak dapat diaudit ulang saat prompt diperbaiki.

### Perintah

```bash
# siapkan database dulu
cargo run -p po-app -- migrate
cargo run -p po-app -- doctor            # cek Tesseract, Poppler, API key, prompt, dataset

# ekstraksi satu berkas (mock, tanpa API key)
cargo run -p po-app -- extract data/synthetic/documents/PO-0001/source.pdf --dry-run --json

# ekstraksi nyata + simpan ke DB
cargo run -p po-app -- extract data/synthetic/documents/PO-0001/source.pdf

# lihat teks OCR-nya (untuk analisis error E-OCR; berguna menyiapkan source.txt dataset)
cargo run -p po-app -- extract <berkas> --dry-run --dump-text

# dengan model cloud
LLM_PROVIDER=openai OPENAI_API_KEY=sk-... \
  cargo run -p po-app -- extract <berkas> --dry-run --json

# dengan Tesseract (perlu fitur + libtesseract)
OCR_ENGINE=tesseract TESSDATA_PREFIX=/usr/share/tesseract-ocr/5/tessdata \
  cargo run --features tesseract -p po-app -- extract <foto.jpg>
```

---

## 3. Mode Mock: dua fungsi yang berbeda

| Mode | Dipakai untuk | Keluaran |
|---|---|---|
| `OCR_ENGINE=mock` | demo luring, unit test | teks dari `source.txt` pendamping, atau teks pengganti generik |
| `LLM_PROVIDER=mock` | baseline pembanding di BAB 5 | JSON hasil **heuristik** dari teks OCR |
| `eval --fixture` | menguji alur evaluasi & kalibrasi | ground truth **dirusak terkendali** (drop field / flip digit / drop unit) |

Mode ketiga sengaja ada: tanpa API key, kita tetap bisa menguji "apakah sistem menandai
kesalahan dengan benar?" — yaitu inti dari *confidence scoring* — dengan mengukur
**presisi auto-accept** pada data yang kesalahannya kita kendalikan sendiri.

Peringatan yang harus ditulis di skripsi: **mode mock bukan model bahasa.** Ia baseline.
Selisih akurasi baseline vs provider sungguhan adalah bukti kontribusi LLM; tanpa baseline,
klaim itu tidak bisa dipertahankan.

---

## 4. Biner `eval`

```bash
# baseline heuristik pada seluruh dokumen (cepat, tanpa API key)
cargo run -p eval -- --dataset data/synthetic/documents --provider mock

# hanya kategori tertentu, batasi 10 dokumen
cargo run -p eval -- --provider mock --category photo --limit 10

# model cloud
cargo run -p eval -- --provider openai --model gpt-4o-mini

# mode fixture: menguji jalur evaluasi & kalibrasi confidence
cargo run -p eval -- --provider mock --fixture --drop-field 0.20 --digit-flip 0.20
```

Keluaran: `eval/report.md` (tabel siap tempel), `eval/metrics.csv`, `eval/details.csv`
(daftar kesalahan per field — bahan analisis taksonomi error di `docs/06` §4).

### Metrik yang dihitung

| Metrik | Arti |
|---|---|
| TP / FP / FN / TN per field | dasar semua metrik |
| Precision, Recall, F1 | per field (dikelompokkan lewat `items[]`) |
| Mikro & makro F1 | gambaran keseluruhan, dua cara agregasi |
| Dokumen tepat 100% | dokumen yang seluruh field-nya benar |
| **Presisi auto-accept** | dari field yang sistem terima tanpa review, berapa yang benar — **metrik paling praktis**, inti E6 |
| Distribusi keputusan | berapa dokumen auto-accepted / review / reject |

TN dilaporkan terpisah agar metrik tidak bisa "dinaikkan" dengan menjawab `null` untuk
semuanya: recall akan langsung jatuh.

---

## 5. Hasil Pratinjau (dijalankan di sandbox)

Karena sandbox tidak memiliki toolchain Rust, `tools/eval/preview.py` (mirror Python)
dijalankan untuk memvalidasi logika. Cakupan: 24 dokumen PDF digital (30 dokumen scan/foto
butuh Tesseract sehingga dilewati).

| Field | N | Precision | Recall | F1 |
|---|---|---|---|---|
| po_number | 24 | 1.000 | 1.000 | 1.000 |
| po_date | 24 | 1.000 | 1.000 | 1.000 |
| supplier.name | 24 | 1.000 | 1.000 | 1.000 |
| supplier.npwp | 24 | 1.000 | 1.000 | 1.000 |
| subtotal | 24 | 1.000 | 1.000 | 1.000 |
| tax_amount | 24 | 1.000 | 1.000 | 1.000 |
| total_amount | 24 | 1.000 | 1.000 | 1.000 |
| items[].description | 117 | 1.000 | 1.000 | 1.000 |
| items[].qty / unit / unit_price / line_total | 117 | 1.000 | 1.000 | 1.000 |

**Mikro F1 = 1.000.**

### Kenapa ini bukan kabar baik (tulis apa adanya di skripsi)

1. PDF digital sudah tersusun linear; membacanya kembali adalah pekerjaan pola tata letak,
   bukan penalaran. Baseline heuristik pun sanggup.
2. **Bottleneck sesungguhnya ada di OCR** — 30 dokumen scan/foto tidak terukur di sini.
3. Angka ini berguna sebagai **baseline wajib**: tanpa itu, klaim "LLM meningkatkan akurasi"
   tidak dapat dibuktikan.

### Tiga bug nyata yang tertangkap pratinjau ini

| Bug | Gejala | Perbaikan |
|---|---|---|
| Label `total` cocok dengan `Subtotal` | `total_amount` terisi nilai subtotal | cocok persis didahulukan, baru awalan |
| Persentase dibaca sebagai nominal | `PPN 11% 249.700` → 11 | token ber-`%` dilewati |
| Tukar hari/bulan pada tanggal numerik | `18/09/2026` gagal | coba DD/MM → YYYY/MM/DD → MM/DD dengan validasi kalender |

Ketiganya diperbaiki di Rust (`crates/po-llm/src/mock.rs`) **dan** di mirror Python, dan
masing-masing kini punya unit test regresi. Ini contoh konkret mengapa validasi silang
antara dua implementasi berguna — bahan BAB 4.

---

## 6. Status & Yang Belum Ada (Fase C–D)

| Bagian | Status | Rencana |
|---|---|---|
| `po-ocr` Tesseract | ✅ kode, **belum diuji** (butuh libtesseract) | jalankan E1 di laptop: CER/WER mentah vs +preprocessing |
| `po-ocr::preprocess` | ✅ kode (deskew ±5°, kontras, Otsu), diuji unit; **belum diuji pada pindaian nyata** | bandingkan dengan `eval compare --texts tesseract,tesseract-pre` |
| `po-llm` OpenAI/Gemini/Groq | ✅ kode, **belum diuji** (butuh API key) | jalankan E2/E3 saat key tersedia |
| `po-llm` multimodal (E4) | ✅ kode (`extract_image`, base64, batas 4 MB), **belum diuji** | `eval compare --inputs teks,gambar` dengan model vision |
| Pipeline + DB | ✅ | — |
| Biner `eval` | ✅ | E0–E6b: lihat `docs/10` §1.2 |
| Web (Axum SSR + JSON API) | ✅ | Fase C selesai: upload, daftar PO, halaman review — tanpa JS/WASM (`docs/16`) |
| Auth & RBAC | ✅ | Fase C (`po-auth`, sesi cookie) |
| Uji SUS | ⬜ | Fase D — butuh responden |

---

## 7. Biaya & Batas Eksperimen

Perkiraan untuk 200 dokumen (angka kasar, cek harga terkini):

| Skenario | Token per dokumen | Perkiraan biaya total |
|---|---|---|
| Model kecil (`gpt-4o-mini` kelas), 200 dokumen | ~1.200 | di bawah Rp 40.000 |
| 6 kali eksperimen penuh (E2/E3/E4 ulang) | — | puluhan ribu rupiah |

Karena itu: **tidak ada alasan untuk tidak menjalankan seluruh eksperimen.** Yang mahal
bukan biaya API, melainkan waktu menyiapkan dataset dan menganalisis error.

Praktik yang disarankan:
- Iterasi prompt dengan `--limit 10` (murah & cepat), final dengan dataset penuh.
- Simpan `eval/report.md` per percobaan dengan nama berbeda (`report_v1_prompt.md`, …)
  agar tabel perbandingan BAB 5 tinggal menyusun.
- Jangan pernah menjalankan eksperimen pada 30% data uji akhir sebelum prompt dibekukan.
