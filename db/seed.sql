-- Data contoh untuk demo & uji antarmuka.
--
-- Kata sandi akun contoh di bawah TIDAK dapat dipakai untuk masuk: nilai hash-nya
-- sengaja berupa placeholder yang valid secara sintaks (agar login menghasilkan
-- "sandi salah", bukan error 500). Buat akun nyata dengan:
--
--   PO_PASSWORD='Rahasia123!' cargo run -p po-app -- create-user \
--       --email admin@example.com --name Administrator --role admin
--
-- Pada penyebaran demo, akun contoh ini boleh dihapus:
--   DELETE FROM users WHERE email LIKE '%@example.com';

INSERT OR IGNORE INTO users (email, name, password_hash, role) VALUES
  ('admin@example.com', 'Administrator', '$argon2id$v=19$m=19456,t=2,p=1$cG8tZXh0cmFjdG9yLXNsdA==$uPkeQddg/3Yri0GTCGdAsw8iG1n4fVg9YaPKkx+o/WA=', 'admin'),
  ('staf@example.com',  'Staf Pengadaan', '$argon2id$v=19$m=19456,t=2,p=1$cG8tZXh0cmFjdG9yLXNsdA==$uPkeQddg/3Yri0GTCGdAsw8iG1n4fVg9YaPKkx+o/WA=', 'staf'),
  ('pimpinan@example.com', 'Pimpinan', '$argon2id$v=19$m=19456,t=2,p=1$cG8tZXh0cmFjdG9yLXNsdA==$uPkeQddg/3Yri0GTCGdAsw8iG1n4fVg9YaPKkx+o/WA=', 'pimpinan');

INSERT OR IGNORE INTO suppliers (name, name_norm, npwp, address, email, phone, status) VALUES
  ('PT Sinar Abadi Teknik', 'sinar abadi teknik', '01.234.567.8-012.000',
   'Jl. Industri Raya No. 12, Tangerang', 'sales@sinarabadi.co.id', '021-5550123', 'verified'),
  ('CV Mitra Listrik Nusantara', 'mitra listrik nusantara', '02.345.678.9-013.000',
   'Jl. Gatot Subroto No. 88, Jakarta Selatan', 'order@mitralistrik.co.id', '021-5550987', 'verified');

-- Nomor PO contoh sengaja memakai rentang 9000x, DI LUAR rentang dataset sintetis
-- (PO/2026/00001 … PO/2026/00200 yang dibuat tools/dataset/build.py). Sebelumnya contoh
-- ini memakai PO/2026/90001 dan PO/2026/90002: di dataset 54 dokumen keduanya kebetulan
-- kosong, tetapi dataset 200 memuat keduanya, sehingga `db/seed.sql` + `data/synthetic/
-- seed.sql` gagal dimuat bersama dengan "UNIQUE constraint failed: po_number".
-- Gejalanya menyesatkan (terlihat seperti seed sintetis yang rusak), jadi diperbaiki di
-- sumbernya: contoh manual tidak boleh memakai nomor yang mungkin dihasilkan generator.

-- PO 90001: contoh PO digital (semua field lengkap, aritmatika konsisten)
INSERT OR IGNORE INTO purchase_orders
  (po_number, po_date, supplier_id, buyer_name, buyer_npwp, subtotal, tax_rate, tax_amount,
   shipping, discount, total_amount, currency, payment_terms, delivery_date, status, created_by)
VALUES
  ('PO/2026/90001', '2026-11-20', 1, 'PT Nusantara Jaya', '05.987.654.3-011.000',
   2270000, 0.11, 249700, 0, 0, 2519700, 'IDR',
   '30 hari setelah invoice', '2026-12-05', 'approved', 2);

-- po_id diambil lewat nomor PO agar seed tetap benar walau database sudah berisi data lain
INSERT OR IGNORE INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total) VALUES
  ((SELECT id FROM purchase_orders WHERE po_number = 'PO/2026/90001'), 1, 'Kabel NYM 2x1.5 mm', 100, 'meter', 12500, 1250000),
  ((SELECT id FROM purchase_orders WHERE po_number = 'PO/2026/90001'), 2, 'MCB 10A Schneider', 12, 'pcs', 85000, 1020000);

-- PO 2: contoh hasil ekstraksi berstatus needs_review.
-- Aritmatikanya konsisten; status needs_review dipakai karena ada field berkeyakinan
-- rendah (skenario: "diskon tidak terbaca"), sehingga operator harus mengonfirmasi.
-- Baris audit di bawah mencatat koreksi total yang dilakukan operator.
INSERT OR IGNORE INTO purchase_orders
  (po_number, po_date, supplier_id, buyer_name, subtotal, tax_rate, tax_amount,
   shipping, discount, total_amount, currency, status, created_by)
VALUES
  ('PO/2026/90002', '2026-11-22', 2, 'PT Nusantara Jaya',
   5000000, 0.11, 550000, 0, 0, 5550000, 'IDR', 'needs_review', 2);

INSERT OR IGNORE INTO po_items (po_id, line_no, description, qty, unit, unit_price, line_total) VALUES
  ((SELECT id FROM purchase_orders WHERE po_number = 'PO/2026/90002'), 1, 'Panel Distribusi 12 MCB', 1, 'unit', 5000000, 5000000);

-- Contoh jejak audit: operator mengoreksi total pada PO 2 setelah review
INSERT OR IGNORE INTO audit_entries (po_id, user_id, field_path, machine_value, final_value, action)
VALUES ((SELECT id FROM purchase_orders WHERE po_number = 'PO/2026/90002'),
        2, 'total_amount', '5500000', '5550000', 'corrected');

-- Pengaturan awal aplikasi
INSERT OR REPLACE INTO app_settings (key, value) VALUES
  ('llm_provider', 'mock'),          -- ganti ke 'openai'|'gemini'|'groq' saat demo daring
  ('llm_model', 'gpt-4o-mini'),
  ('prompt_version', 'v2'),
  ('auto_accept_threshold', '0.85'),
  ('review_threshold', '0.60');
