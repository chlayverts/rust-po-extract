# Ground Truth Dataset (tidak di-commit)

Folder ini **sengaja di-.gitignore** karena berisi dokumen PO nyata (data komersial).
Hanya `README.md` ini yang disimpan di repo.

## Struktur per dokumen

```
data/ground_truth/PO-001/
├── source.pdf        # berkas asli (dianonimkan bila perlu)
├── expected.json     # ground truth, format = RawExtraction TERNORMALISASI
└── notes.md          # kategori dokumen, kesulitan, catatan anotasi
```

`notes.md` minimal berisi:

```markdown
Kategori : scan bersih / foto HP / PDF digital / rusak
DPI      : 300
Kondisi  : miring 3 derajat, ada bayangan di kanan bawah
Kesulitan: kolom harga menyatu dengan deskripsi pada baris 3
Anotator : <inisial>, <tanggal>
Perlu dicek ulang: line_total baris 2 (tidak terbaca jelas)
```

## Format `expected.json`

Gunakan skema di [`docs/03-model-data-dan-validasi.md`](../../docs/03-model-data-dan-validasi.md) §2,
**tanpa** field `confidence`. Nominal berupa integer rupiah; tanggal ISO-8601; nilai tidak ada = `null`.

Skema JSON-nya bisa dipakai untuk validasi cepat:

```bash
python3 -c "import json,glob;[json.load(open(p)) for p in glob.glob('data/ground_truth/*/expected.json')]"
```

## Anotasi kedua (kesepakatan antar-anotator)

Anotator pertama mengisi `expected.json` seperti biasa. Anotator kedua **tidak mengubah**
berkas itu; ia menulis berkas sendiri di folder yang sama:

```
data/ground_truth/PO-001/
├── expected.json             # anotator 1 (dipakai sebagai jawaban benar)
└── expected.kedua.json       # anotator 2 — nama bebas, asal berpola expected.<inisial>.json
```

Hitung kesepakatannya dengan:

```bash
make eval-siap            # periksa struktur, skema, dan kesiapan E1–E4
make eval-kesepakatan     # persentase kesepakatan + Cohen's kappa per dokumen
```

Pemeriksa itu menolak `total_amount` berupa float, tanggal non-ISO, dan `confidence` di ground
truth — tiga kesalahan yang tetap berupa "JSON sah" tetapi membuat angka akurasi salah tanpa
ada yang menyadarinya.

## Aturan Anotasi

1. Isi manual dari dokumen asli — **jangan** mengambil nilai dari hasil sistem (menghindari sirkularitas).
2. 5 dokumen pertama dianotasi oleh 2 orang → hitung kesepakatan, catat di BAB 5 (metodologi).
3. Jika dokumen ambigu (angka tidak terbaca), tulis `null` dan jelaskan di `notes.md`.
4. Nomor PO duplikat antar dokumen harus dihindari (mengganggu indeks unik `purchase_orders.po_number`).
5. Pembagian: 70% untuk pengembangan prompt, 30% disimpan untuk uji akhir — jangan dicampur.
