-- Skema database Sistem Administrasi Pengadaan (SQLite; kompatibel PostgreSQL dengan penyesuaian tipe)
-- Konvensi: snake_case, semua nominal INTEGER rupiah (bukan float) untuk menghindari galat pembulatan.
PRAGMA foreign_keys = ON;

CREATE TABLE users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    email         TEXT    NOT NULL UNIQUE,
    name          TEXT    NOT NULL,
    password_hash TEXT    NOT NULL,                      -- argon2id
    role          TEXT    NOT NULL CHECK (role IN ('admin','staf','pimpinan')),
    is_active     INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE suppliers (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT    NOT NULL,
    name_norm  TEXT    NOT NULL,                         -- hasil normalisasi untuk pencocokan
    npwp       TEXT,                                     -- format 00.000.000.0-000.000
    address    TEXT,
    email      TEXT,
    phone      TEXT,
    status     TEXT    NOT NULL DEFAULT 'unverified'
                       CHECK (status IN ('verified','unverified')),
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX idx_suppliers_npwp ON suppliers(npwp) WHERE npwp IS NOT NULL;
CREATE INDEX idx_suppliers_name_norm ON suppliers(name_norm);

CREATE TABLE purchase_orders (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    po_number     TEXT    NOT NULL,
    po_date       TEXT    NOT NULL,                      -- ISO-8601
    supplier_id   INTEGER REFERENCES suppliers(id),
    buyer_name    TEXT,
    buyer_npwp    TEXT,
    subtotal      INTEGER NOT NULL DEFAULT 0,
    tax_rate      REAL    NOT NULL DEFAULT 0.11,
    tax_amount    INTEGER NOT NULL DEFAULT 0,
    shipping      INTEGER NOT NULL DEFAULT 0,
    discount      INTEGER NOT NULL DEFAULT 0,
    total_amount  INTEGER NOT NULL DEFAULT 0,
    currency      TEXT    NOT NULL DEFAULT 'IDR',
    payment_terms TEXT,
    delivery_date TEXT,
    notes         TEXT,
    -- 0003: prioritas dokumen. 'urgent' = PO bertanda SEGERA/mendesak; antrean review
    -- mendahulukannya. `priority_source` mencatat dasar penetapannya ('dokumen' bila
    -- label terbaca di berkas, 'manual' bila ditetapkan operator) — dua asal yang
    -- berbeda tidak boleh tercampur saat dihitung di BAB 5.
    priority        TEXT    NOT NULL DEFAULT 'normal'
                    CHECK (priority IN ('normal','urgent')),
    priority_source TEXT    CHECK (priority_source IS NULL OR priority_source IN ('dokumen','manual','dataset')),
    status        TEXT    NOT NULL DEFAULT 'draft'
                  CHECK (status IN ('draft','extracted','needs_review','auto_accepted','approved','rejected')),
    created_by    INTEGER REFERENCES users(id),
    created_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX idx_po_number ON purchase_orders(po_number);
CREATE INDEX idx_po_status ON purchase_orders(status);
CREATE INDEX idx_po_date ON purchase_orders(po_date);
-- Antrean tinjauan diurutkan: mendesak dulu, lalu tanggal. Indeks menopang urutan itu
-- tanpa memindai seluruh tabel (halaman /po dan dasbor adalah halaman paling sering dibuka).
CREATE INDEX idx_po_priority ON purchase_orders(priority, po_date);

CREATE TABLE po_items (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id       INTEGER NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
    line_no     INTEGER NOT NULL,
    description TEXT    NOT NULL,
    qty         REAL    NOT NULL DEFAULT 0,
    unit        TEXT,
    unit_price  INTEGER NOT NULL DEFAULT 0,
    line_total  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (po_id, line_no)
);

CREATE TABLE attachments (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id       INTEGER REFERENCES purchase_orders(id) ON DELETE CASCADE,
    job_id      INTEGER,
    file_path   TEXT    NOT NULL,                        -- relatif terhadap data/uploads
    file_name   TEXT    NOT NULL,
    mime_type   TEXT    NOT NULL,
    size_bytes  INTEGER NOT NULL,
    sha256      TEXT    NOT NULL,
    page_count  INTEGER,
    note        TEXT,                                    -- catatan operator saat unggah (migrasi 0004)
    created_at  TEXT    NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX idx_attachments_sha ON attachments(sha256);

CREATE TABLE extraction_jobs (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id              INTEGER REFERENCES purchase_orders(id) ON DELETE SET NULL,
    attachment_id      INTEGER REFERENCES attachments(id),
    status             TEXT    NOT NULL DEFAULT 'queued'
                       CHECK (status IN ('queued','ocr','extracting','validating','needs_review',
                                         'auto_accepted','approved','failed')),
    ocr_engine         TEXT,                             -- 'tesseract-5.3.0 ind+eng'
    llm_provider       TEXT,                             -- 'openai' | 'gemini' | 'groq' | 'mock'
    llm_model          TEXT,                             -- 'gpt-4o-mini' dst.
    prompt_version     TEXT,                             -- 'v1' | 'v2' ... (untuk eksperimen BAB 5)
    raw_ocr_text       TEXT,
    raw_llm_output     TEXT,
    overall_confidence REAL,
    error_message      TEXT,
    tokens_used        INTEGER,
    latency_ms         INTEGER,
    created_at         TEXT    NOT NULL DEFAULT (datetime('now')),
    finished_at        TEXT,
    -- Kapan job gagal ini boleh dicoba lagi (NULL = tidak akan dicoba otomatis).
    -- Diisi `finish_job_gagal`; migrasi 0005.
    next_attempt_at    TEXT
);
CREATE INDEX idx_jobs_status ON extraction_jobs(status);
CREATE INDEX idx_jobs_retry ON extraction_jobs(status, next_attempt_at);

-- Satu baris per field hasil ekstraksi: inti dari confidence & evaluasi per-field
CREATE TABLE extraction_fields (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id           INTEGER NOT NULL REFERENCES extraction_jobs(id) ON DELETE CASCADE,
    field_path       TEXT    NOT NULL,                   -- 'po_number', 'items[2].unit_price'
    raw_value        TEXT,                               -- apa adanya dari OCR/LLM
    normalized_value TEXT,                               -- setelah normalisasi po-core
    confidence       REAL    NOT NULL DEFAULT 0,
    validation_flags TEXT,                               -- JSON array kode V1..V8
    page             INTEGER,
    bbox_x0          REAL, bbox_y0 REAL, bbox_x1 REAL, bbox_y1 REAL
);
CREATE INDEX idx_fields_job ON extraction_fields(job_id);

-- Jejak audit: nilai mesin vs nilai final (bukti human-in-the-loop)
CREATE TABLE audit_entries (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id        INTEGER REFERENCES extraction_jobs(id) ON DELETE CASCADE,
    po_id         INTEGER REFERENCES purchase_orders(id) ON DELETE CASCADE,
    user_id       INTEGER REFERENCES users(id),
    field_path    TEXT    NOT NULL,
    machine_value TEXT,
    final_value   TEXT,
    action        TEXT    NOT NULL CHECK (action IN ('corrected','accepted','rejected')),
    created_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX idx_audit_job ON audit_entries(job_id);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Sesi login. Cookie hanya membawa token acak; data sesi hidup di sini agar
-- logout dapat mencabut akses seketika (lihat crates/po-auth).
CREATE TABLE sessions (
    token_hash TEXT    PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_sessions_user ON sessions (user_id);
CREATE INDEX idx_sessions_expires ON sessions (expires_at);
