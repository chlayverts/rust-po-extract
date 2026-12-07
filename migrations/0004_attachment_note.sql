-- =============================================================================
-- Migrasi 0004 — catatan unggahan pada lampiran
--
-- Formulir unggah sudah mengirim `note` (mis. "PO dari vendor A, batch September")
-- tetapi nilai itu hanya ditampilkan sekali di halaman konfirmasi lalu dibuang —
-- tidak tersimpan di mana pun, sehingga hilang begitu operator menutup tab.
--
-- Catatan itu penting untuk alur antrean: berkas diproses belakangan oleh worker,
-- dan tanpa catatan operator tidak lagi tahu berkas mana yang dimaksud. Kolom
-- `attachments.note` menyimpannya bersama lampiran (bukan di `purchase_orders.notes`,
-- karena PO belum ada saat berkas diunggah).
--
-- ALTER TABLE dipakai (bukan menulis ulang 0001) karena 0001 sudah diterapkan di
-- database yang ada; `make check-schema` memastikan db/schema.sql menghasilkan
-- struktur yang sama.
-- =============================================================================

ALTER TABLE attachments ADD COLUMN note TEXT;
