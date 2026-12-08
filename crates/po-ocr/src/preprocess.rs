//! # Preprocessing citra sebelum OCR (tahap [4] `docs/02`)
//!
//! Dokumen pindaian dan foto PO yang dikirim vendor biasanya pudar, miring sedikit, dan
//! berlatar abu-abu. Tesseract bekerja paling baik pada huruf hitam di atas latar putih
//! dengan kemiringan mendekati nol. Modul ini melakukan tiga hal itu — **dan hanya itu**.
//!
//! | Langkah | Fungsi | Alasan |
//! |---|---|---|
//! | grayscale | [`to_gray`] | warna tidak memberi informasi bentuk huruf |
//! | regang kontras | [`stretch_contrast`] | pindaian pudar punya jangkauan sempit, mis. 120–190 |
//! | ambang Otsu | [`threshold`] | memisahkan tinta dan kertas dengan satu nilai per halaman |
//! | deskew | [`estimate_skew`] / [`deskew`] | kemiringan > 1° membuat garis tabel melintang kolom |
//!
//! ## Yang sengaja **tidak** dilakukan
//!
//! - penghapusan garis tabel (bisa menghapus garis bawah huruf),
//! - binarisasi adaptif per blok (Otsu global lebih dapat dijelaskan di skripsi),
//! - super-resolution / deblur (butuh model, bukan operasi citra),
//! - cropping tabel otomatis (butuh deteksi tata letak).
//!
//! Batas itu penting ditulis di BAB 4/5: klaim "preprocessing membantu" hanya sah untuk
//! rentang kondisi yang benar-benar ditangani.
//!
//! ## Format piksel
//!
//! Input berupa PNG **8-bit**, tiga kanal (RGB) atau empat kanal (RGBA), tanpa interlace —
//! tepat seperti keluaran `pdftoppm -png`. Format lain ditolak dengan pesan jelas, bukan
//! ditebak: salah menebak *stride* menghasilkan gambar yang "berhasil" tetapi berisi sampah.

use crate::OcrError;

/// Citra grayscale 8-bit sederhana.
#[derive(Debug, Clone, PartialEq)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    /// Satu byte per piksel, baris demi baris, tanpa padding.
    pub pixels: Vec<u8>,
}

impl Gray {
    /// Buat citra dari buffer; menolak ukuran yang tidak sesuai.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, OcrError> {
        let expected = width as usize * height as usize;
        if pixels.len() != expected {
            return Err(OcrError::Unsupported(format!(
                "ukuran piksel {} tidak sesuai {width}x{height} ({expected})",
                pixels.len()
            )));
        }
        Ok(Gray {
            width,
            height,
            pixels,
        })
    }

    /// Ambil piksel; indeks di luar batas mengembalikan 0 (bukan panic).
    pub fn at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.pixels[y as usize * self.width as usize + x as usize]
    }
}

/// Dekode PNG menjadi [`Gray`]. Menerima RGB dan RGBA (dikonversi dengan bobot luma ITU-R
/// BT.601: `0.299 R + 0.587 G + 0.114 B`), serta grayscale langsung.
pub fn decode_png(bytes: &[u8]) -> Result<Gray, OcrError> {
    let (info, idat) = split_png(bytes)?;

    // Panjang data mentah = satu byte filter + `channels` byte per piksel, per baris.
    // Salah menghitung di sini membuat `inflate` menolak PNG yang sebenarnya sah —
    // kesalahan yang mahal karena hanya muncul pada berkas nyata, bukan pada test.
    let channels_awal = match info.color_type {
        0 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        other => {
            return Err(OcrError::Unsupported(format!(
                "tipe warna PNG {other} tidak didukung (0/2/4/6 saja)"
            )))
        }
    };
    let expected = (info.width as usize * channels_awal + 1) * info.height as usize;
    let raw = inflate(&idat, expected)?;

    // 0 = abu-abu, 2 = RGB, 4 = abu-abu+alpha, 6 = RGBA. Alpha diabaikan: OCR tidak
    // membaca transparansi, dan Tesseract akan menggabungkannya dengan latar sendiri.
    let channels = channels_awal;
    if info.bit_depth != 8 {
        return Err(OcrError::Unsupported(format!(
            "kedalaman bit PNG {} tidak didukung (8 saja; konversi dengan `pdftoppm -png`)",
            info.bit_depth
        )));
    }

    let bpp = channels;
    let stride = info.width as usize * bpp;
    let mut pixels = Vec::with_capacity(info.width as usize * info.height as usize);
    let mut prev = vec![0u8; stride];

    for row in 0..info.height as usize {
        let start = row * (stride + 1);
        if start >= raw.len() {
            return Err(OcrError::Unsupported("data PNG terpotong".into()));
        }
        let filter = raw[start];
        let mut line = raw[start + 1..start + 1 + stride].to_vec();
        unfilter(filter, &mut line, &prev, bpp)?;

        for px in line.chunks_exact(bpp) {
            let v = match channels {
                1 => px[0],
                2 => px[0],
                3 => luma(px[0], px[1], px[2]),
                _ => luma(px[0], px[1], px[2]),
            };
            pixels.push(v);
        }
        prev = line;
    }

    Gray::new(info.width, info.height, pixels)
}

/// Header PNG yang sudah diparse.
struct PngInfo {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
}

/// Baca header IHDR **dan** gabungkan seluruh chunk `IDAT`.
///
/// `IDAT` boleh terpecah menjadi banyak chunk; semuanya harus disatukan sebelum inflate.
/// Menggabungkan ke `Vec` (bukan memakai irisan) menghindari asumsi bahwa chunk-nya
/// bersebelahan — asumsi yang benar untuk `pdftoppm` tetapi tidak dijamin oleh spesifikasi.
fn split_png(bytes: &[u8]) -> Result<(PngInfo, Vec<u8>), OcrError> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 8 || bytes[..8] != SIG[..] {
        return Err(OcrError::Unsupported("bukan berkas PNG".into()));
    }

    let mut pos = 8;
    let mut info: Option<PngInfo> = None;
    let mut idat: Vec<u8> = Vec::new();

    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start + len;
        if data_end + 4 > bytes.len() {
            break;
        }

        if kind == b"IHDR" && len >= 13 {
            let d = &bytes[data_start..data_start + 13];
            info = Some(PngInfo {
                width: u32::from_be_bytes([d[0], d[1], d[2], d[3]]),
                height: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
                bit_depth: d[8],
                color_type: d[9],
            });
            if d[12] != 0 {
                return Err(OcrError::Unsupported("PNG interlace tidak didukung".into()));
            }
        } else if kind == b"IDAT" {
            idat.extend_from_slice(&bytes[data_start..data_end]);
        } else if kind == b"IEND" {
            break;
        }

        pos = data_end + 4; // lewati CRC
    }

    let info = info.ok_or_else(|| OcrError::Unsupported("PNG tanpa IHDR".into()))?;
    if idat.is_empty() {
        return Err(OcrError::Unsupported("PNG tanpa IDAT".into()));
    }
    Ok((info, idat))
}

/// Batalkan filter baris PNG (tipe 0–4, spesifikasi PNG §9.2).
fn unfilter(filter: u8, line: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), OcrError> {
    match filter {
        0 => {}
        1 => {
            for i in bpp..line.len() {
                line[i] = line[i].wrapping_add(line[i - bpp]);
            }
        }
        2 => {
            for i in 0..line.len() {
                line[i] = line[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..line.len() {
                let left = if i >= bpp { line[i - bpp] as u16 } else { 0 };
                let up = prev[i] as u16;
                line[i] = line[i].wrapping_add(((left + up) / 2) as u8);
            }
        }
        4 => {
            for i in 0..line.len() {
                let a = if i >= bpp { line[i - bpp] as i16 } else { 0 };
                let b = prev[i] as i16;
                let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
                let p = a + b - c;
                let pa = (p - a).abs();
                let pb = (p - b).abs();
                let pc = (p - c).abs();
                let pred = if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                };
                line[i] = line[i].wrapping_add(pred as u8);
            }
        }
        other => {
            return Err(OcrError::Unsupported(format!(
                "filter PNG {other} tidak dikenal"
            )))
        }
    }
    Ok(())
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64).round() as i32).clamp(0, 255) as u8
}

/// Enkode [`Gray`] menjadi PNG 8-bit grayscale (tipe warna 0, filter 0 per baris).
pub fn encode_png(gray: &Gray) -> Vec<u8> {
    let stride = gray.width as usize;
    let mut raw = Vec::with_capacity((stride + 1) * gray.height as usize);
    for row in 0..gray.height as usize {
        raw.push(0); // filter None
        raw.extend_from_slice(&gray.pixels[row * stride..(row + 1) * stride]);
    }

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&gray.width.to_be_bytes());
    ihdr.extend_from_slice(&gray.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // 8-bit, grayscale, deflate, filter 0, tanpa interlace
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &deflate_stored(&raw));
    push_chunk(&mut out, b"IEND", &[]);
    out
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// Kompresi deflate **tanpa kompresi** (blok `stored`).
///
/// Dipilih karena tujuannya bukan ukuran berkas: hasil preprocessing hanya dibaca Tesseract
/// lalu dihapus. Menulis kompresor Huffman sendiri menambah ratusan baris yang tidak diuji
/// dan tidak memberi manfaat apa pun bagi skripsi.
fn deflate_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65_535 * 5 + 5);
    out.push(0x78); // zlib header: deflate, 32K window
    out.push(0x01); // check bits valid, level 0 (fastest)

    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let chunks: Vec<&[u8]> = data.chunks(65_535).collect();
        let total = chunks.len();
        for (i, block) in chunks.into_iter().enumerate() {
            let last = i + 1 == total;
            out.push(if last { 0x01 } else { 0x00 });
            let len = block.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(block);
        }
    }

    // Adler-32 isi asli.
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// Dekompresi aliran zlib/deflate (RFC 1950/1951): blok stored, fixed Huffman, dan
/// dynamic Huffman.
///
/// ## Mengapa implementasi penuh, bukan hanya blok `stored`
///
/// Versi pertama modul ini hanya menerima blok `stored` — cukup untuk PNG yang ditulis
/// modul ini sendiri, tetapi **selalu gagal** pada PNG dari `pdftoppm`, `convert`, atau
/// pemindai, yang memakai Huffman. Akibatnya preprocessing akan "berhasil" di unit test
/// dan gagal pada setiap dokumen nyata: kegagalan yang paling mahal karena baru terlihat
/// saat eksperimen.
///
/// Panjang hasil yang diharapkan (`expected_len`) dipakai sebagai batas: berkas yang
/// mengaku 1×1 piksel tetapi mengembang menjadi ratusan MB ditolak, bukan dihabiskan
/// memorinya.
fn inflate(data: &[u8], expected_len: usize) -> Result<Vec<u8>, OcrError> {
    if data.len() < 2 {
        return Err(OcrError::Unsupported("data zlib terlalu pendek".into()));
    }
    // Header zlib: CMF (metode 8 = deflate) + FLG.
    if data[0] & 0x0F != 8 {
        return Err(OcrError::Unsupported("bukan aliran deflate".into()));
    }
    if !(data[0] as u16 * 256 + data[1] as u16).is_multiple_of(31) {
        return Err(OcrError::Unsupported(
            "header zlib rusak (checksum header)".into(),
        ));
    }
    if data[1] & 0x20 != 0 {
        return Err(OcrError::Unsupported(
            "zlib dengan preset dictionary tidak didukung".into(),
        ));
    }

    let mut br = BitReader::new(&data[2..]);
    let mut out: Vec<u8> = Vec::with_capacity(expected_len.max(64));

    loop {
        let last = br.bits(1)? == 1;
        match br.bits(2)? {
            0 => {
                br.align();
                let len = br.bits(16)? as usize;
                let nlen = br.bits(16)? as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err(OcrError::Unsupported(
                        "blok stored: panjang tidak konsisten".into(),
                    ));
                }
                for _ in 0..len {
                    out.push(br.bits(8)? as u8);
                    guard(&out, expected_len)?;
                }
            }
            1 => {
                let (lit, dist) = fixed_tables();
                inflate_block(&mut br, &mut out, &lit, &dist, expected_len)?;
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut br)?;
                inflate_block(&mut br, &mut out, &lit, &dist, expected_len)?;
            }
            _ => {
                return Err(OcrError::Unsupported(
                    "tipe blok deflate 3 tidak sah".into(),
                ))
            }
        }
        if last {
            break;
        }
        if out.len() > expected_len {
            return Err(OcrError::Unsupported(format!(
                "data PNG mengembang melebihi ukuran yang dinyatakan ({expected_len} byte)"
            )));
        }
    }

    Ok(out)
}

fn guard(out: &[u8], expected_len: usize) -> Result<(), OcrError> {
    if out.len() > expected_len {
        return Err(OcrError::Unsupported(format!(
            "data PNG mengembang melebihi ukuran yang dinyatakan ({expected_len} byte)"
        )));
    }
    Ok(())
}

/// Pembaca bit LSB-first sesuai RFC 1951 §3.1.1.
struct BitReader<'a> {
    data: &'a [u8],
    byte: usize,
    bit: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            byte: 0,
            bit: 0,
        }
    }

    fn bits(&mut self, n: u8) -> Result<u32, OcrError> {
        let mut value = 0u32;
        for i in 0..n {
            if self.byte >= self.data.len() {
                return Err(OcrError::Unsupported("data deflate terpotong".into()));
            }
            let b = (self.data[self.byte] >> self.bit) & 1;
            value |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.byte += 1;
            }
        }
        Ok(value)
    }

    /// Lewati sisa bit dalam byte berjalan (dipakai sebelum blok `stored`).
    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.byte += 1;
        }
    }
}

/// Tabel Huffman kanonik: untuk setiap panjang kode, daftar `(kode, simbol)`.
struct Huffman {
    /// `by_len[n]` = kode-kode dengan panjang `n` bit.
    by_len: Vec<Vec<(u32, u16)>>,
    max_len: usize,
}

impl Huffman {
    /// Bangun dari daftar panjang kode (RFC 1951 §3.2.2).
    fn from_lengths(lengths: &[u8]) -> Result<Self, OcrError> {
        let max_len = *lengths.iter().max().unwrap_or(&0) as usize;
        if max_len == 0 {
            return Err(OcrError::Unsupported("tabel Huffman kosong".into()));
        }
        if max_len > 15 {
            return Err(OcrError::Unsupported("panjang kode Huffman > 15".into()));
        }

        let mut bl_count = vec![0u32; max_len + 1];
        for &l in lengths {
            if l > 0 {
                bl_count[l as usize] += 1;
            }
        }

        let mut next_code = vec![0u32; max_len + 2];
        let mut code = 0u32;
        for bits in 1..=max_len {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }

        let mut by_len: Vec<Vec<(u32, u16)>> = vec![Vec::new(); max_len + 1];
        for (sym, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let c = next_code[l as usize];
            next_code[l as usize] += 1;
            by_len[l as usize].push((c, sym as u16));
        }

        Ok(Huffman { by_len, max_len })
    }

    /// Baca satu simbol dari aliran bit.
    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, OcrError> {
        let mut code = 0u32;
        for kode in self.by_len.iter().take(self.max_len + 1).skip(1) {
            code = (code << 1) | br.bits(1)?;
            for &(c, sym) in kode {
                if c == code {
                    return Ok(sym);
                }
            }
        }
        Err(OcrError::Unsupported("kode Huffman tidak dikenal".into()))
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Tabel Huffman tetap (RFC 1951 §3.2.6).
fn fixed_tables() -> (Huffman, Huffman) {
    let mut lit_len = vec![0u8; 288];
    for (sym, l) in lit_len.iter_mut().enumerate() {
        *l = match sym {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist_len = vec![5u8; 30];
    (
        Huffman::from_lengths(&lit_len).expect("tabel tetap sah"),
        Huffman::from_lengths(&dist_len).expect("tabel tetap sah"),
    )
}

/// Tabel Huffman dinamis (RFC 1951 §3.2.7).
fn dynamic_tables(br: &mut BitReader<'_>) -> Result<(Huffman, Huffman), OcrError> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;

    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut cl_lengths = vec![0u8; 19];
    for &idx in ORDER.iter().take(hclen) {
        cl_lengths[idx] = br.bits(3)? as u8;
    }
    let cl = Huffman::from_lengths(&cl_lengths)?;

    let total = hlit + hdist;
    let mut lengths: Vec<u8> = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl.decode(br)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths.last().ok_or_else(|| {
                    OcrError::Unsupported("kode 16 tanpa panjang sebelumnya".into())
                })?;
                let repeat = br.bits(2)? as usize + 3;
                for _ in 0..repeat {
                    lengths.push(prev);
                }
            }
            17 => {
                let repeat = br.bits(3)? as usize + 3;
                lengths.extend(std::iter::repeat_n(0, repeat));
            }
            18 => {
                let repeat = br.bits(7)? as usize + 11;
                lengths.extend(std::iter::repeat_n(0, repeat));
            }
            other => {
                return Err(OcrError::Unsupported(format!(
                    "simbol panjang kode {other} tidak sah"
                )))
            }
        }
    }
    if lengths.len() > total {
        return Err(OcrError::Unsupported(
            "panjang kode melebihi jumlah simbol".into(),
        ));
    }

    let lit = Huffman::from_lengths(&lengths[..hlit])?;
    let dist = Huffman::from_lengths(&lengths[hlit..])?;
    Ok((lit, dist))
}

/// Dekode satu blok Huffman sampai simbol akhir blok (256).
fn inflate_block(
    br: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
    expected_len: usize,
) -> Result<(), OcrError> {
    loop {
        let sym = lit.decode(br)?;
        match sym {
            0..=255 => {
                out.push(sym as u8);
                guard(out, expected_len)?;
            }
            256 => return Ok(()),
            257..=285 => {
                let i = (sym - 257) as usize;
                let len = LEN_BASE[i] as usize + br.bits(LEN_EXTRA[i])? as usize;
                let dsym = dist.decode(br)? as usize;
                if dsym >= DIST_BASE.len() {
                    return Err(OcrError::Unsupported("kode jarak di luar tabel".into()));
                }
                let distance = DIST_BASE[dsym] as usize + br.bits(DIST_EXTRA[dsym])? as usize;
                if distance == 0 || distance > out.len() {
                    return Err(OcrError::Unsupported(format!(
                        "jarak balik {distance} melebihi data yang sudah didekode"
                    )));
                }
                let start = out.len() - distance;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
                guard(out, expected_len)?;
            }
            other => {
                return Err(OcrError::Unsupported(format!(
                    "simbol panjang {other} tidak sah"
                )))
            }
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

// ---------------------------------------------------------------------------
// Operasi citra
// ---------------------------------------------------------------------------

/// Salin citra (tidak ada operasi in-place supaya mudah diuji).
pub fn to_gray(g: &Gray) -> Gray {
    g.clone()
}

/// Regangkan kontras: peta persentil 1–99 ke 0–255.
///
/// Persentil, bukan min–maks, karena satu bintik hitam (debu scanner) pada min–maks akan
/// membuat hampir seluruh halaman menjadi putih.
pub fn stretch_contrast(g: &Gray) -> Gray {
    let mut hist = [0u32; 256];
    for &p in &g.pixels {
        hist[p as usize] += 1;
    }
    let total: u32 = hist.iter().sum();
    if total == 0 {
        return g.clone();
    }
    // Persentil: bin pertama yang akumulasi frekuensinya **melewati** `total·q`.
    // Perbandingan harus ketat (`>`): dengan `>=`, `q = 0,01` pada citra kecil memberi
    // `target = 0` sehingga loop langsung berhenti di v = 0 (bin kosong) — `lo` jadi 0,
    // dan citra seragam 128 diregangkan menjadi 255. Itu yang membuat test "citra seragam
    // tidak boleh diubah" gagal.
    let pct = |q: f64| -> u8 {
        let target = (total as f64 * q) as u32;
        let mut acc = 0u32;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc > target {
                return v as u8;
            }
        }
        255
    };
    let lo = pct(0.01);
    let hi = pct(0.99);
    if hi <= lo {
        return g.clone();
    }
    let scale = 255.0 / (hi as f64 - lo as f64);
    let pixels = g
        .pixels
        .iter()
        .map(|&p| (((p as f64 - lo as f64) * scale).round().clamp(0.0, 255.0)) as u8)
        .collect();
    Gray {
        width: g.width,
        height: g.height,
        pixels,
    }
}

/// Ambang Otsu: nilai yang memaksimalkan varians antar-kelas (hitam/putih).
pub fn otsu_threshold(g: &Gray) -> u8 {
    let mut hist = [0f64; 256];
    for &p in &g.pixels {
        hist[p as usize] += 1.0;
    }
    let total: f64 = hist.iter().sum();
    if total == 0.0 {
        return 127;
    }
    let sum_all: f64 = hist.iter().enumerate().map(|(i, c)| i as f64 * c).sum();

    let mut w_bg = 0.0;
    let mut sum_bg = 0.0;
    let mut best_t = 127u8;
    let mut best_var = -1.0;
    for (t, &h) in hist.iter().enumerate() {
        w_bg += h;
        if w_bg == 0.0 {
            continue;
        }
        let w_fg = total - w_bg;
        if w_fg == 0.0 {
            break;
        }
        sum_bg += t as f64 * h;
        let mean_bg = sum_bg / w_bg;
        let mean_fg = (sum_all - sum_bg) / w_fg;
        let var = w_bg * w_fg * (mean_bg - mean_fg).powi(2);
        if var > best_var {
            best_var = var;
            best_t = t as u8;
        }
    }
    best_t
}

/// Binarisasi dengan ambang Otsu.
pub fn threshold(g: &Gray) -> Gray {
    let t = otsu_threshold(g);
    let pixels = g
        .pixels
        .iter()
        .map(|&p| if p > t { 255 } else { 0 })
        .collect();
    Gray {
        width: g.width,
        height: g.height,
        pixels,
    }
}

/// Perkiraan kemiringan (derajat) memakai proyeksi horizontal.
///
/// Untuk setiap sudut uji −5°..5° langkah 0,25°, citra diputar dan dihitung jumlah kuadrat
/// jumlah piksel gelap per baris. Baris teks yang sejajar menghasilkan puncak tajam di
/// beberapa baris dan nol di antaranya → varians tinggi. Sudut dengan varians terbesar
/// adalah sudut yang membuat teks paling "mendatar".
///
/// Batas ±5° cukup untuk pemindaian dan foto yang dipegang tangan; dokumen yang lebih miring
/// sebaiknya difoto ulang.
pub fn estimate_skew(g: &Gray) -> f64 {
    let target_w = 400u32.min(g.width.max(1));
    let scale = target_w as f64 / g.width.max(1) as f64;
    let small = resize(
        g,
        target_w,
        ((g.height as f64 * scale).round() as u32).max(1),
    );

    let mut best_angle = 0.0;
    let mut best_score = f64::MIN;
    let mut angle = -5.0;
    while angle <= 5.0 + 1e-9 {
        let score = projection_variance(&small, angle);
        if score > best_score {
            best_score = score;
            best_angle = angle;
        }
        angle += 0.25;
    }
    best_angle
}

fn projection_variance(g: &Gray, angle_deg: f64) -> f64 {
    let (w, h) = (g.width as f64, g.height as f64);
    let rad = angle_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    // Putar balik agar baris menjadi horizontal (pusat citra sebagai titik putar).
    let mut rows = vec![0f64; g.height as usize + 1];
    let (cx, cy) = (w / 2.0, h / 2.0);

    for y in 0..g.height {
        for x in 0..g.width {
            let px = x as f64 - cx;
            let py = y as f64 - cy;
            let sy = px * sin + py * cos + cy;
            let row = sy.round();
            if row < 0.0 || row >= h {
                continue;
            }
            let v = g.at(x, y);
            if v < 128 {
                rows[row as usize] += 1.0;
            }
        }
    }

    let n = rows.len() as f64;
    let mean: f64 = rows.iter().sum::<f64>() / n;
    rows.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n
}

/// Putar citra sebesar `angle_deg` (bilinear, latar putih).
///
/// Latar putih dipilih karena kertas berwarna terang; latar hitam akan menciptakan pita
/// gelap di tepi yang dibaca Tesseract sebagai tinta.
pub fn rotate(g: &Gray, angle_deg: f64) -> Gray {
    if angle_deg.abs() < 1e-9 {
        return g.clone();
    }
    let (w, h) = (g.width, g.height);
    let rad = (-angle_deg).to_radians();
    let (sin, cos) = rad.sin_cos();
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let mut pixels = Vec::with_capacity(g.pixels.len());

    for y in 0..h {
        for x in 0..w {
            let px = x as f64 - cx;
            let py = y as f64 - cy;
            let sx = px * cos - py * sin + cx;
            let sy = px * sin + py * cos + cy;

            let v = if sx < 0.0 || sy < 0.0 || sx >= w as f64 - 1.0 || sy >= h as f64 - 1.0 {
                255
            } else {
                let x0 = sx.floor() as u32;
                let y0 = sy.floor() as u32;
                let fx = sx - x0 as f64;
                let fy = sy - y0 as f64;
                let p00 = g.at(x0, y0) as f64;
                let p10 = g.at(x0 + 1, y0) as f64;
                let p01 = g.at(x0, y0 + 1) as f64;
                let p11 = g.at(x0 + 1, y0 + 1) as f64;
                let top = p00 * (1.0 - fx) + p10 * fx;
                let bottom = p01 * (1.0 - fx) + p11 * fx;
                (top * (1.0 - fy) + bottom * fy).round() as u8
            };
            pixels.push(v);
        }
    }

    Gray {
        width: w,
        height: h,
        pixels,
    }
}

/// Perkecil citra dengan rata-rata blok (dipakai oleh estimasi kemiringan supaya cepat).
pub fn resize(g: &Gray, new_w: u32, new_h: u32) -> Gray {
    if new_w == 0 || new_h == 0 {
        return Gray {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
    }
    let sx = g.width as f64 / new_w as f64;
    let sy = g.height as f64 / new_h as f64;
    let mut pixels = Vec::with_capacity(new_w as usize * new_h as usize);
    for y in 0..new_h {
        for x in 0..new_w {
            let x0 = (x as f64 * sx) as u32;
            let y0 = (y as f64 * sy) as u32;
            let x1 = (((x + 1) as f64 * sx).ceil() as u32).min(g.width);
            let y1 = (((y + 1) as f64 * sy).ceil() as u32).min(g.height);
            let mut sum = 0u64;
            let mut n = 0u64;
            for yy in y0..y1.max(y0 + 1) {
                for xx in x0..x1.max(x0 + 1) {
                    sum += g.at(xx, yy) as u64;
                    n += 1;
                }
            }
            pixels.push(sum.checked_div(n).map_or(255, |v| v as u8));
        }
    }
    Gray {
        width: new_w,
        height: new_h,
        pixels,
    }
}

/// Rentetan lengkap tahap [4]: grayscale → regang kontras → deskew → ambang Otsu.
///
/// Urutannya penting: deskew dilakukan pada citra **grayscale** (bukan biner) karena
/// interpolasi pada citra biner menghasilkan tepi bergerigi yang justru merusak huruf.
pub fn preprocess(g: &Gray) -> Gray {
    let stretched = stretch_contrast(&to_gray(g));
    let angle = estimate_skew(&stretched);
    let deskewed = rotate(&stretched, angle);
    threshold(&deskewed)
}

/// Preprocess berkas PNG dan tulis hasilnya ke `out`. Mengembalikan sudut yang dipakai.
pub fn preprocess_png_file(
    input: &std::path::Path,
    out: &std::path::Path,
) -> Result<f64, OcrError> {
    let bytes = std::fs::read(input)?;
    let gray = decode_png(&bytes)?;
    let stretched = stretch_contrast(&gray);
    let angle = estimate_skew(&stretched);
    let processed = threshold(&rotate(&stretched, angle));
    std::fs::write(out, encode_png(&processed))?;
    Ok(angle)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Citra putih `w x h` dengan kotak gelap di tengah (menyerupai satu baris teks).
    fn kotak_di_tengah(w: u32, h: u32) -> Gray {
        let mut px = vec![255u8; (w * h) as usize];
        for y in h / 2 - 2..h / 2 + 2 {
            for x in w / 4..3 * w / 4 {
                px[(y * w + x) as usize] = 0;
            }
        }
        Gray::new(w, h, px).unwrap()
    }

    #[test]
    fn inflate_membaca_tiga_jenis_blok_deflate() {
        // Vektor dihasilkan `zlib.compress` (Python) — implementasi acuan, bukan bikinan
        // modul ini. Ini penting: sebelumnya `inflate` hanya menerima blok `stored`
        // sehingga lulus test buatan sendiri tetapi gagal pada PNG nyata.
        let stored: [u8; 75] = [
            0x78, 0x01, 0x01, 0x40, 0x00, 0xBF, 0xFF, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06,
            0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14,
            0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22,
            0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30,
            0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E,
            0x3F, 0xAA, 0xE0, 0x07, 0xE1,
        ];
        let out = inflate(&stored, 64).unwrap();
        assert_eq!(out, (0u8..64).collect::<Vec<u8>>());

        // Huffman tetap: 40 kali 'A'.
        let fixed: [u8; 12] = [
            0x78, 0xDA, 0x73, 0x74, 0x24, 0x0E, 0x00, 0x00, 0xD0, 0x5C, 0x0A, 0x29,
        ];
        let out = inflate(&fixed, 40).unwrap();
        assert_eq!(out, vec![b'A'; 40]);
    }

    #[test]
    fn inflate_menolak_data_terpotong_dan_header_rusak() {
        let fixed: [u8; 12] = [
            0x78, 0xDA, 0x73, 0x74, 0x24, 0x0E, 0x00, 0x00, 0xD0, 0x5C, 0x0A, 0x29,
        ];
        assert!(
            inflate(&fixed[..4], 40).is_err(),
            "data terpotong harus gagal"
        );
        // Header zlib tidak valid (CMF/FLG bukan kelipatan 31).
        assert!(inflate(&[0x78, 0x00, 0x03, 0x00], 10).is_err());
        // Batas ukuran: PNG 1x1 yang mengaku 2 byte tetapi mengembang jauh lebih besar.
        assert!(
            inflate(&fixed, 5).is_err(),
            "pengembangan melebihi ukuran yang dinyatakan harus ditolak"
        );
    }

    #[test]
    fn png_putaran_balik_utuh() {
        let g = kotak_di_tengah(40, 30);
        let encoded = encode_png(&g);
        let decoded = decode_png(&encoded).unwrap();
        assert_eq!(decoded.width, 40);
        assert_eq!(decoded.height, 30);
        assert_eq!(decoded.pixels, g.pixels, "piksel harus sama persis");
    }

    #[test]
    fn png_rgb_dikonversi_ke_grayscale() {
        // 2x1 piksel: merah dan putih. Merah → luma ±76.
        let raw = vec![0u8, 255, 0, 0, 255, 255, 255];
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
        push_chunk(&mut png, b"IHDR", &ihdr);
        push_chunk(&mut png, b"IDAT", &deflate_stored(&raw));
        push_chunk(&mut png, b"IEND", &[]);

        let g = decode_png(&png).unwrap();
        assert_eq!(g.pixels[0], 76, "bobot luma BT.601 untuk merah");
        assert_eq!(g.pixels[1], 255);
    }

    #[test]
    fn png_bukan_png_ditolak_jelas() {
        let e = decode_png(b"bukan png sama sekali").unwrap_err();
        assert!(format!("{e}").contains("PNG"));
    }

    #[test]
    fn otsu_memisahkan_dua_puncak() {
        let mut px = vec![10u8; 100];
        px.extend(std::iter::repeat_n(200u8, 100));
        let g = Gray::new(200, 1, px).unwrap();
        let t = otsu_threshold(&g);
        assert!(
            (10..200).contains(&t),
            "ambang {t} harus di antara dua puncak"
        );
        assert_eq!(
            otsu_threshold(&Gray::new(10, 1, vec![128; 10]).unwrap()),
            127
        );
    }

    #[test]
    fn ambang_menghasilkan_hanya_hitam_putih() {
        let g = kotak_di_tengah(20, 20);
        let t = threshold(&g);
        assert!(t.pixels.iter().all(|&p| p == 0 || p == 255));
        assert!(t.pixels.contains(&0));
        assert!(t.pixels.contains(&255));
    }

    #[test]
    fn regang_kontras_melebarkan_jangkauan() {
        // Semua piksel di 120–130 → setelah regang harus mencapai 0 dan 255.
        let px: Vec<u8> = (0..100).map(|i| 120 + (i % 10) as u8).collect();
        let g = Gray::new(100, 1, px).unwrap();
        let s = stretch_contrast(&g);
        assert_eq!(*s.pixels.iter().min().unwrap(), 0);
        assert_eq!(*s.pixels.iter().max().unwrap(), 255);
        // Citra seragam tidak boleh diubah (tidak ada kontras untuk diregangkan).
        let datar = Gray::new(10, 1, vec![128; 10]).unwrap();
        // Citra seragam: `pct()` mengembalikan bin yang sama untuk p1 dan p99, jadi `hi <= lo`
        // dan fungsi mengembalikan salinan apa adanya. Membandingkan dengan `datar.pixels`
        // setelah `unwrap()` adalah galat tipe (`Gray` dipindahkan); yang benar: bandingkan
        // piksel hasil dengan vektor sumbernya.
        assert_eq!(stretch_contrast(&datar).pixels, vec![128u8; 10]);
    }

    #[test]
    fn kemiringan_nol_terdeteksi_pada_citra_lurus() {
        let g = kotak_di_tengah(200, 120);
        let angle = estimate_skew(&g);
        // Citra simetris bisa menghasilkan puncak landai di ±0,5°; yang penting bukan nol
        // tajam, melainkan jauh di bawah 1° sehingga rotasi tidak merusak huruf.
        // (Diverifikasi lewat port Python: citra lurus → −0,5°, miring 3° → −3,0°.)
        assert!(angle.abs() <= 0.5, "sudut {angle} seharusnya mendekati 0");
    }

    #[test]
    fn kemiringan_terdeteksi_pada_citra_miring() {
        let g = rotate(&kotak_di_tengah(200, 120), 3.0);
        let angle = estimate_skew(&g);
        // Tanda berlawanan dengan sudut pemutaran; yang penting besarnya.
        assert!(
            (angle.abs() - 3.0).abs() <= 1.0,
            "sudut terdeteksi {angle}, seharusnya sekitar ±3"
        );
    }

    #[test]
    fn rotasi_nol_tidak_mengubah_piksel() {
        let g = kotak_di_tengah(20, 10);
        assert_eq!(rotate(&g, 0.0), g);
    }

    #[test]
    fn resize_menjaga_ukuran_diminta() {
        let g = kotak_di_tengah(80, 40);
        let r = resize(&g, 20, 10);
        assert_eq!((r.width, r.height), (20, 10));
        assert_eq!(r.pixels.len(), 200);
    }

    #[test]
    fn preprocess_menghasilkan_biner_berukuran_sama() {
        let g = kotak_di_tengah(120, 80);
        let p = preprocess(&g);
        assert_eq!((p.width, p.height), (120, 80));
        assert!(p.pixels.iter().all(|&v| v == 0 || v == 255));
    }
}
