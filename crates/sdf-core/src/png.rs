//! Minimal PNG encoder: 8-bit RGB (colour type 2), no interlace.
//!
//! The zlib stream is made of stored (uncompressed) DEFLATE blocks
//! of at most 65535 bytes each, with an Adler-32 trailer. CRC-32
//! (IEEE, reflected polynomial 0xEDB88320) is hand-rolled. Every
//! scanline carries filter byte 0 (None). The output is a pure
//! function of the input pixels: deterministic by construction.

/// CRC-32 (IEEE 802.3, reflected) of `data`.
fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            // Reflected polynomial division step.
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Adler-32 of `data` (RFC 1950).
fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

/// Wrap `data` in a zlib stream of stored DEFLATE blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // CMF/FLG: 32 KiB window, deflate, fastest level; 0x7801 is
    // divisible by 31 as RFC 1950 requires.
    out.extend_from_slice(&[0x78, 0x01]);
    if data.is_empty() {
        // One empty final stored block.
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        let mut chunks = data.chunks(65535).peekable();
        while let Some(block) = chunks.next() {
            let is_last = chunks.peek().is_none();
            out.push(if is_last { 0x01 } else { 0x00 });
            let len = block.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(block);
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Encode an 8-bit RGB image as PNG bytes.
///
/// `rgb` must hold exactly `width * height * 3` bytes in row-major
/// order (top row first, R,G,B per pixel).
pub fn write_png_rgb(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgb.len(),
        width * height * 3,
        "rgb buffer length must be width*height*3"
    );

    // Raw scanlines: filter byte 0 before each row.
    let row_len = 1 + 3 * width;
    let mut raw = Vec::with_capacity(row_len * height);
    for y in 0..height {
        raw.push(0u8);
        raw.extend_from_slice(&rgb[y * 3 * width..(y + 1) * 3 * width]);
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // colour type 2 (truecolour RGB)
    ihdr.push(0); // compression method
    ihdr.push(0); // filter method
    ihdr.push(0); // no interlace

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    push_chunk(&mut out, b"IEND", &[]);
    out
}
