//! Minimal PNG codec + base64/hex, std-only.
//!
//! The meister root package carries no PNG dependency (census
//! 2026-12-28: `image` lives only in the standalone canon-core
//! crate), and ponytail says a dependency is not earned by one
//! codec: decode is a from-scratch DEFLATE inflater (RFC 1951) +
//! zlib wrapper (RFC 1950) + PNG unfiltering; encode writes
//! filter-none rows in stored zlib blocks (lossless, larger than a
//! filtering encoder — the atlas is a transport, not an archive).
//! Interop is gated by a fixture written by a standard encoder
//! (see the tests).
//!
//! shortcut: encode uses stored (uncompressed) zlib blocks; upgrade
//! to a filtering/deflating encoder if atlas size ever matters.

/// Pixel cap for decoded images and renders (64 MP class, in the
/// upstream MCP limits' spirit).
pub const MAX_PIXELS: u64 = 64_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA, row-major, top-left origin.
    pub rgba: Vec<u8>,
}

fn err(msg: impl Into<String>) -> String {
    format!("png: {}", msg.into())
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl<'a> Bits<'a> {
    fn need(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.data.len() {
                return Err(err("deflate stream truncated"));
            }
            let byte = self.data[self.pos];
            v |= (((byte >> self.bit) & 1) as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, String> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err(err("deflate code length over 15"));
            }
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l != 0).count()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, bits: &mut Bits) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.need(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(err("deflate bad code"))
    }
}

const LENGTH_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u32; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflate_block(
    bits: &mut Bits,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
    expected_max: usize,
) -> Result<(), String> {
    loop {
        let sym = lit.decode(bits)?;
        match sym {
            0..=255 => {
                out.push(sym as u8);
                if out.len() > expected_max {
                    return Err(err("deflate output exceeds pixel cap"));
                }
            }
            256 => return Ok(()),
            257..=285 => {
                let i = (sym - 257) as usize;
                let len = LENGTH_BASE[i] as usize + bits.need(LENGTH_EXTRA[i])? as usize;
                let dsym = dist.decode(bits)? as usize;
                if dsym >= 30 {
                    return Err(err("deflate bad distance symbol"));
                }
                let d = DIST_BASE[dsym] as usize + bits.need(DIST_EXTRA[dsym])? as usize;
                if d > out.len() {
                    return Err(err("deflate distance too far back"));
                }
                let start = out.len() - d;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
                if out.len() > expected_max {
                    return Err(err("deflate output exceeds pixel cap"));
                }
            }
            _ => return Err(err("deflate bad literal/length symbol")),
        }
    }
}

fn inflate(data: &[u8], expected_max: usize) -> Result<Vec<u8>, String> {
    let mut bits = Bits { data, pos: 0, bit: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = bits.need(1)? == 1;
        let btype = bits.need(2)?;
        match btype {
            0 => {
                bits.align_byte();
                if bits.pos + 4 > data.len() {
                    return Err(err("deflate stored block truncated"));
                }
                let len = u16::from_le_bytes([data[bits.pos], data[bits.pos + 1]]) as usize;
                let nlen = u16::from_le_bytes([data[bits.pos + 2], data[bits.pos + 3]]) as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err(err("deflate stored block length check failed"));
                }
                bits.pos += 4;
                if bits.pos + len > data.len() {
                    return Err(err("deflate stored block overruns stream"));
                }
                out.extend_from_slice(&data[bits.pos..bits.pos + len]);
                bits.pos += len;
            }
            1 => {
                let mut lit_lengths = [0u8; 288];
                lit_lengths[0..144].fill(8);
                lit_lengths[144..256].fill(9);
                lit_lengths[256..280].fill(7);
                lit_lengths[280..288].fill(8);
                let lit = Huffman::new(&lit_lengths)?;
                let dist = Huffman::new(&[5u8; 30])?;
                inflate_block(&mut bits, &lit, &dist, &mut out, expected_max)?;
            }
            2 => {
                let hlit = bits.need(5)? as usize + 257;
                let hdist = bits.need(5)? as usize + 1;
                let hclen = bits.need(4)? as usize + 4;
                if hlit > 288 || hdist > 32 {
                    return Err(err("deflate bad dynamic table counts"));
                }
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut code_lengths = [0u8; 19];
                for i in 0..hclen {
                    code_lengths[ORDER[i]] = bits.need(3)? as u8;
                }
                let code_huff = Huffman::new(&code_lengths)?;
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut i = 0;
                while i < total {
                    let sym = code_huff.decode(&mut bits)?;
                    match sym {
                        0..=15 => { lengths[i] = sym as u8; i += 1; }
                        16 => {
                            if i == 0 { return Err(err("deflate repeat with no previous length")); }
                            let prev = lengths[i - 1];
                            let rep = 3 + bits.need(2)? as usize;
                            if i + rep > total { return Err(err("deflate repeat overruns table")); }
                            for _ in 0..rep { lengths[i] = prev; i += 1; }
                        }
                        17 => {
                            let rep = 3 + bits.need(3)? as usize;
                            if i + rep > total { return Err(err("deflate zero repeat overruns table")); }
                            i += rep;
                        }
                        18 => {
                            let rep = 11 + bits.need(7)? as usize;
                            if i + rep > total { return Err(err("deflate zero repeat overruns table")); }
                            i += rep;
                        }
                        _ => return Err(err("deflate bad code-length symbol")),
                    }
                }
                let lit = Huffman::new(&lengths[..hlit])?;
                let dist = Huffman::new(&lengths[hlit..])?;
                inflate_block(&mut bits, &lit, &dist, &mut out, expected_max)?;
            }
            _ => return Err(err("deflate reserved block type")),
        }
        if out.len() > expected_max {
            return Err(err("deflate output exceeds pixel cap"));
        }
        if last { break; }
    }
    Ok(out)
}

/// Decode a zlib stream (RFC 1950) as PNG's IDAT carries it.
fn unzlib(data: &[u8], expected_max: usize) -> Result<Vec<u8>, String> {
    if data.len() < 6 {
        return Err(err("zlib stream too short"));
    }
    let (cmf, flg) = (data[0], data[1]);
    if cmf & 0x0F != 8 || ((cmf as u32) << 8 | flg as u32) % 31 != 0 {
        return Err(err("zlib header check failed"));
    }
    if flg & 0x20 != 0 {
        return Err(err("zlib preset dictionary not supported"));
    }
    let raw = inflate(&data[2..data.len() - 4], expected_max)?;
    let stored = u32::from_be_bytes([data[data.len() - 4], data[data.len() - 3], data[data.len() - 2], data[data.len() - 1]]);
    if stored != adler32(&raw) {
        return Err(err("zlib adler32 mismatch"));
    }
    Ok(raw)
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78u8, 0x01u8];
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    let mut chunks = data.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(if last { 1 } else { 0 });
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

/// Encode an RGBA image as a PNG (filter-none rows, stored zlib).
pub fn encode_png(img: &Image) -> Vec<u8> {
    let mut raw = Vec::with_capacity((img.width as usize * 4 + 1) * img.height as usize);
    let stride = img.width as usize * 4;
    for y in 0..img.height as usize {
        raw.push(0);
        raw.extend_from_slice(&img.rgba[y * stride..(y + 1) * stride]);
    }
    let mut out = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib_store(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Decode a PNG into straight-alpha RGBA.
pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(err("bad PNG signature"));
    }
    let mut pos = 8usize;
    let (mut width, mut height, mut colour) = (0u32, 0u32, 0u8);
    let mut bit_depth = 0u8;
    let mut idat: Vec<u8> = Vec::new();
    let mut plte: Vec<u8> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut seen_ihdr = false;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let start = pos + 8;
        if start + len + 4 > bytes.len() {
            return Err(err("chunk overruns file"));
        }
        let data = &bytes[start..start + len];
        match kind {
            b"IHDR" => {
                if len != 13 { return Err(err("IHDR length is not 13")); }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                bit_depth = data[8];
                colour = data[9];
                if data[10] != 0 || data[11] != 0 { return Err(err("unknown PNG compression/filter method")); }
                if data[12] != 0 { return Err(err("interlaced PNG not supported")); }
                seen_ihdr = true;
            }
            b"PLTE" => plte = data.to_vec(),
            b"tRNS" => trns = data.to_vec(),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos = start + len + 4;
    }
    if !seen_ihdr { return Err(err("missing IHDR")); }
    if width == 0 || height == 0 { return Err(err("zero-size image")); }
    if width as u64 * height as u64 > MAX_PIXELS { return Err(err("image exceeds the 64 MP cap")); }
    if bit_depth != 8 { return Err(err("only 8-bit PNG is supported")); }
    let channels: usize = match colour {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(err("unknown PNG colour type")),
    };
    let stride = width as usize * channels;
    let expected = (stride + 1) * height as usize;
    let raw = unzlib(&idat, expected)?;
    if raw.len() < expected { return Err(err("image data truncated")); }
    let mut px = vec![0u8; stride * height as usize];
    for y in 0..height as usize {
        let filter = raw[y * (stride + 1)];
        let row = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        let prior: Option<usize> = if y == 0 { None } else { Some(y - 1) };
        for x in 0..stride {
            let a = if x >= channels { px[y * stride + x - channels] } else { 0 };
            let b = prior.map(|p| px[p * stride + x]).unwrap_or(0);
            let c = if x >= channels { prior.map(|p| px[p * stride + x - channels]).unwrap_or(0) } else { 0 };
            let pred = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => {
                    let (a, b, c) = (a as i32, b as i32, c as i32);
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a as u8 } else if pb <= pc { b as u8 } else { c as u8 }
                }
                _ => return Err(err("unknown PNG row filter")),
            };
            px[y * stride + x] = row[x].wrapping_add(pred);
        }
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for i in 0..width as usize * height as usize {
        let o = i * 4;
        match colour {
            6 => rgba[o..o + 4].copy_from_slice(&px[i * 4..i * 4 + 4]),
            2 => { rgba[o] = px[i * 3]; rgba[o + 1] = px[i * 3 + 1]; rgba[o + 2] = px[i * 3 + 2]; rgba[o + 3] = 255; }
            4 => { let v = px[i * 2]; rgba[o] = v; rgba[o + 1] = v; rgba[o + 2] = v; rgba[o + 3] = px[i * 2 + 1]; }
            0 => { let v = px[i]; rgba[o] = v; rgba[o + 1] = v; rgba[o + 2] = v; rgba[o + 3] = 255; }
            3 => {
                let idx = px[i] as usize;
                if idx * 3 + 2 >= plte.len() { return Err(err("palette index out of range")); }
                rgba[o] = plte[idx * 3]; rgba[o + 1] = plte[idx * 3 + 1]; rgba[o + 2] = plte[idx * 3 + 2];
                rgba[o + 3] = if idx < trns.len() { trns[idx] } else { 255 };
            }
            _ => unreachable!(),
        }
    }
    Ok(Image { width, height, rgba })
}

// ---------- base64 / hex (std-only, for data URIs and tool I/O) ----------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut vals = Vec::with_capacity(s.len());
    for (i, ch) in s.chars().enumerate() {
        match ch {
            'A'..='Z' => vals.push((ch as u32 - 'A' as u32) as u8),
            'a'..='z' => vals.push((ch as u32 - 'a' as u32 + 26) as u8),
            '0'..='9' => vals.push((ch as u32 - '0' as u32 + 52) as u8),
            '+' => vals.push(62),
            '/' => vals.push(63),
            '=' => vals.push(64),
            c if c.is_whitespace() => {}
            _ => return Err(format!("base64: invalid character at {i}")),
        }
    }
    if vals.len() % 4 != 0 {
        return Err("base64: length is not a multiple of 4".into());
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3);
    for quad in vals.chunks(4) {
        let pad = quad.iter().filter(|&&v| v == 64).count();
        if pad > 2 || quad[..4 - pad].contains(&64) {
            return Err("base64: misplaced padding".into());
        }
        let n = ((quad[0] as u32) << 18) | (((quad[1] as u32) & 63) << 12) | (((quad[2] as u32) & 63) << 6) | ((quad[3] as u32) & 63);
        out.push((n >> 16) as u8);
        if pad < 2 { out.push((n >> 8) as u8); }
        if pad < 1 { out.push(n as u8); }
    }
    Ok(out)
}

pub fn hex_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 2);
    for b in data {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err("hex: odd length".into());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for (i, pair) in bytes.chunks(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16).ok_or_else(|| format!("hex: invalid digit at {}", i * 2))?;
        let lo = (pair[1] as char).to_digit(16).ok_or_else(|| format!("hex: invalid digit at {}", i * 2 + 1))?;
        out.push((hi * 16 + lo) as u8);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4x4 RGBA PNG written by a standard encoder (zlib level 9,
    /// dynamic-Huffman DEFLATE) - the interop control for the
    /// from-scratch inflater.
    const FIXTURE_HEX: &str = "89504e470d0a1a0a0000000d4948445200000004000000040806000000a9f19e7e000000424944415478da63f8cfc0f01f0c19fe0301430303087089c86918d9b80544a5e45580c51999985958d9d83938b9b879184e4c4b316268f8efa0e894fc9f47c9c20f0027fb15fb4cab23d50000000049454e44ae426082";

    #[test]
    fn decodes_standard_encoder_png() {
        let bytes = hex_decode(FIXTURE_HEX).unwrap();
        let img = decode_png(&bytes).unwrap();
        assert_eq!((img.width, img.height), (4, 4));
        assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[12..16], &[255, 255, 0, 128]);
        assert_eq!(&img.rgba[60..64], &[12, 34, 56, 78]);
    }

    #[test]
    fn encode_decode_round_trip() {
        let img = Image { width: 3, height: 2, rgba: (0..24).collect() };
        let bytes = encode_png(&img);
        assert_eq!(decode_png(&bytes).unwrap(), img);
    }

    #[test]
    fn corrupt_png_refused() {
        assert!(decode_png(b"not a png").is_err());
        assert!(decode_png(&[]).is_err());
        let mut bad = hex_decode(FIXTURE_HEX).unwrap();
        bad[40] ^= 0xFF;
        assert!(decode_png(&bad).is_err());
    }

    #[test]
    fn base64_and_hex_round_trip() {
        let data: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        assert_eq!(hex_decode(&hex_encode(&data)).unwrap(), data);
        assert!(base64_decode("a!==").is_err());
    }
}
