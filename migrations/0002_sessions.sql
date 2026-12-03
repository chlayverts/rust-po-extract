-- =============================================================================
-- Migrasi 0002 — sesi login
--
-- Cookie hanya membawa token acak 256-bit; data sesi (peran, kedaluwarsa) hidup
-- di tabel ini sehingga logout benar-benar mencabut akses.
-- Token disimpan dalam bentuk hash: bocornya tabel tidak memberi sesi aktif.
-- =============================================================================

CREATE TABLE sessions (
    token_hash TEXT    PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_sessions_user ON sessions (user_id);
CREATE INDEX idx_sessions_expires ON sessions (expires_at);
