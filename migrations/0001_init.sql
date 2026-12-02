-- =============================================================================
-- Migrasi 0001 — inisialisasi skema
-- Sumber kebenaran: db/schema.sql (versi baca-manusia).
-- Jalankan `make check-schema` untuk memastikan keduanya identik.
--
-- Konvensi:
--  - semua nominal uang INTEGER rupiah (bukan REAL) agar rekonsiliasi pasti
--  - semua tanggal TEXT ISO-8601 (YYYY-MM-DD)
--  - status dibatasi CHECK constraint agar data kotor tidak bisa masuk
-- =============================================================================

CREATE TABLE users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    email         TEXT    NOT NULL UNIQUE,
    name          TEXT    NOT NULL,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL CHECK (role IN ('admin', 'staf', 'pimpinan')),
    is_active     INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE suppliers (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT    NOT NULL,
    name_norm  TEXT    NOT NULL,
    npwp       TEXT,
    address    TEXT,
    email      TEXT,
    phone      TEXT,
    status     TEXT    NOT NULL DEFAULT 'unverified'
                       CHECK (status IN ('verified', 'unverified')),
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE UNIQUE INDEX idx_suppliers_npwp ON suppliers (npwp) WHERE npwp IS NOT NULL;
CREATE INDEX idx_suppliers_name_norm ON suppliers (name_norm);

CREATE TABLE purchase_orders (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    po_number     TEXT    NOT NULL,
    po_date       TEXT    NOT NULL,
    supplier_id   INTEGER REFERENCES suppliers (id),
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
    status        TEXT    NOT NULL DEFAULT 'draft'
                  CHECK (status IN ('draft', 'extracted', 'needs_review', 'auto_accepted', 'approved', 'rejected')),
    created_by    INTEGER REFERENCES users (id),
    created_at    TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE UNIQUE INDEX idx_po_number ON purchase_orders (po_number);
CREATE INDEX idx_po_status ON purchase_orders (status);
CREATE INDEX idx_po_date ON purchase_orders (po_date);

CREATE TABLE po_items (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id       INTEGER NOT NULL REFERENCES purchase_orders (id) ON DELETE CASCADE,
    line_no     INTEGER NOT NULL,
    description TEXT    NOT NULL,
    qty         REAL    NOT NULL DEFAULT 0,
    unit        TEXT,
    unit_price  INTEGER NOT NULL DEFAULT 0,
    line_total  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (po_id, line_no)
);

CREATE TABLE attachments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id      INTEGER REFERENCES purchase_orders (id) ON DELETE CASCADE,
    job_id     INTEGER,
    file_path  TEXT    NOT NULL,
    file_name  TEXT    NOT NULL,
    mime_type  TEXT    NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256     TEXT    NOT NULL,
    page_count INTEGER,
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_attachments_sha ON attachments (sha256);

CREATE TABLE extraction_jobs (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    po_id              INTEGER REFERENCES purchase_orders (id) ON DELETE SET NULL,
    attachment_id      INTEGER REFERENCES attachments (id),
    status             TEXT    NOT NULL DEFAULT 'queued'
                       CHECK (status IN ('queued', 'ocr', 'extracting', 'validating',
                                         'needs_review', 'auto_accepted', 'approved', 'failed')),
    ocr_engine         TEXT,
    llm_provider       TEXT,
    llm_model          TEXT,
    prompt_version     TEXT,
    raw_ocr_text       TEXT,
    raw_llm_output     TEXT,
    overall_confidence REAL,
    error_message      TEXT,
    tokens_used        INTEGER,
    latency_ms         INTEGER,
    created_at         TEXT    NOT NULL DEFAULT (datetime('now')),
    finished_at        TEXT
);

CREATE INDEX idx_jobs_status ON extraction_jobs (status);

CREATE TABLE extraction_fields (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id           INTEGER NOT NULL REFERENCES extraction_jobs (id) ON DELETE CASCADE,
    field_path       TEXT    NOT NULL,
    raw_value        TEXT,
    normalized_value TEXT,
    confidence       REAL    NOT NULL DEFAULT 0,
    validation_flags TEXT,
    page             INTEGER,
    bbox_x0          REAL,
    bbox_y0          REAL,
    bbox_x1          REAL,
    bbox_y1          REAL
);

CREATE INDEX idx_fields_job ON extraction_fields (job_id);

CREATE TABLE audit_entries (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id        INTEGER REFERENCES extraction_jobs (id) ON DELETE CASCADE,
    po_id         INTEGER REFERENCES purchase_orders (id) ON DELETE CASCADE,
    user_id       INTEGER REFERENCES users (id),
    field_path    TEXT    NOT NULL,
    machine_value TEXT,
    final_value   TEXT,
    action        TEXT    NOT NULL CHECK (action IN ('corrected', 'accepted', 'rejected')),
    created_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_audit_job ON audit_entries (job_id);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
