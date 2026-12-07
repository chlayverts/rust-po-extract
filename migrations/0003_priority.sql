-- =============================================================================
-- Migrasi 0003 — prioritas dokumen (PO bertanda mendesak)
--
-- Sebagian Purchase Order datang dengan tanda SEGERA. Tanpa kolom prioritas, tanda itu
-- hanya teks di dalam `notes` dan antrean tinjauan tetap urut tanggal — dokumen mendesak
-- bisa menunggu paling belakang justru karena datang belakangan.
--
-- Dua kolom, bukan satu:
--   priority        : 'normal' | 'urgent' (dipakai untuk pengurutan & filter)
--   priority_source : dari mana nilainya berasal (`dokumen` bila label terbaca di berkas,
--                     `manual` bila operator menetapkannya, `dataset` untuk seed sintetis).
--
-- `priority_source` penting untuk kejujuran BAB 5: presisi deteksi hanya boleh dihitung
-- dari baris ber-`priority_source='dokumen'`. Bila asal tidak dicatat, "deteksi berhasil"
-- bisa berarti operator sudah menandainya lebih dulu.
--
-- ALTER TABLE dipakai (bukan menulis ulang 0001) karena 0001 sudah diterapkan di database
-- yang ada; `make check-schema` memastikan db/schema.sql menghasilkan struktur yang sama.
-- =============================================================================

ALTER TABLE purchase_orders ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal'
    CHECK (priority IN ('normal', 'urgent'));

ALTER TABLE purchase_orders ADD COLUMN priority_source TEXT
    CHECK (priority_source IS NULL OR priority_source IN ('dokumen', 'manual', 'dataset'));

-- Urutan antrean: mendesak dulu, lalu tanggal terbaru. Indeks mengikuti urutan itu.
CREATE INDEX idx_po_priority ON purchase_orders (priority, po_date);
