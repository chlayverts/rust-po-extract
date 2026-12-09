-- =============================================================================
-- Migrasi 0005 — percobaan ulang job ekstraksi yang gagal
--
-- Sebelum ini, kegagalan ekstraksi bersifat **final**: `pending_uploads` memilih
-- lampiran yang belum punya job sama sekali, dan `finish_job(..., 'failed')` membuat
-- job permanen. Akibatnya kegagalan **sesaat** — LLM menjawab 503 setelah retry
-- internal habis, atau Tesseract kehabisan memori sekali — membuat berkas itu tidak
-- akan pernah diproses lagi. Operator hanya melihat "1 pekerjaan ekstraksi gagal" di
-- dasbor, tanpa cara mencoba ulang selain menghapus baris database dengan tangan.
--
-- `next_attempt_at` menyimpan kapan job gagal boleh dicoba lagi (NULL = tidak akan
-- dicoba otomatis). Waktu disimpan sebagai TEXT UTC dengan format `datetime('now')`
-- yang sama seperti kolom waktu lain, supaya perbandingan bisa dilakukan SQLite.
--
-- Jumlah kegagalan **tidak** disimpan di sini: ia dihitung dari riwayat job per
-- lampiran (`COUNT(*) ... WHERE status = 'failed'`). Satu sumber kebenaran, dan tidak
-- bisa menyimpang dari kenyataan baris yang ada.
--
-- Indeks kecil ini menjaga query antrean (`status = 'failed' AND next_attempt_at <=
-- now`) tetap murah ketika tabel job bertambah panjang.
-- =============================================================================

ALTER TABLE extraction_jobs ADD COLUMN next_attempt_at TEXT;

CREATE INDEX idx_jobs_retry ON extraction_jobs(status, next_attempt_at);
