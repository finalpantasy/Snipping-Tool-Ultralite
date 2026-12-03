//! Multi-threaded PNG encoding that writes the exact bytes the single-thread
//! `image` encoder writes with `CompressionType::Fast` and `FilterType::Adaptive`.
//! That is also what `PngEncoder::new` and `ImageFormat::Png` write: image
//! 0.25 defaults to both. Clipboard, Save, auto-save, History and Pin use it.
//!
//! That preset is png 0.18's "ultra fast" path: every row is filtered with the
//! adaptive (minimum sum of absolute differences) heuristic, then coded with
//! fdeflate's fixed Huffman table as one dynamic block. Rows never share a
//! back-reference, so the coded bits of a row depend only on that row and the
//! raw row above it. Rows are split into strips, each strip is filtered and
//! coded on its own thread (its first row filters against the last raw row of
//! the strip above), and the strips' bit streams are spliced at bit level into
//! one block. Adler-32 is computed per strip and combined. The result is
//! byte-for-byte the file the serial encoder writes, including its stored
//! (uncompressed) fallback for content the fixed table would grow.
//!
//! The Huffman table, run coder and block header follow fdeflate 0.3.7
//! (`compress.rs`, `tables.rs`), MIT OR Apache-2.0; the adaptive filter
//! follows png 0.18.1 (`filter/mod.rs`), MIT OR Apache-2.0. Both crates are
//! already in the dependency graph through `image`.

/// Below this many pixels the serial encoder is used; thread start-up costs
/// more than the split saves (measured with `examples/png_parallel_bench.rs`).
pub const PARALLEL_MIN_PIXELS: usize = 512 * 512;
/// Rows per strip are chosen so each strip holds at least this many bytes.
const MIN_STRIP_BYTES: usize = 1 << 20;
/// More strips than this stop paying off and only add merge work.
const MAX_STRIPS: usize = 16;

/// Encode straight RGBA8 pixels as PNG, identical to
/// `PngEncoder::new_with_quality(Fast, Adaptive)`, on several threads when
/// the image is large enough to benefit.
pub fn encode_rgba_fast(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    // The strip path indexes rows directly; reject a mismatched buffer here
    // the way the image encoder does, instead of panicking on a worker.
    if (pixels.len() as u64) != u64::from(width) * u64::from(height) * 4 {
        return Err(format!(
            "PNG input is {} bytes, expected {width} x {height} RGBA",
            pixels.len()
        ));
    }
    let strips = strip_count(width, height, pixels.len());
    if strips <= 1 {
        return encode_rgba_serial(pixels, width, height);
    }
    Ok(encode_rgba_strips(pixels, width, height, strips))
}

/// The single-thread `image` encoder this module reproduces.
pub fn encode_rgba_serial(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(pixels, width, height, image::ExtendedColorType::Rgba8)
    .map_err(|e| e.to_string())?;
    Ok(png)
}

/// Write `encode_rgba_fast` output to `out`.
pub fn write_rgba_fast<W: std::io::Write>(
    out: &mut W,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Result<(), String> {
    let png = encode_rgba_fast(pixels, width, height)?;
    out.write_all(&png).map_err(|e| e.to_string())
}

/// 1 means "use the serial encoder": small images, a buffer that does not
/// match the size (the serial encoder reports that), or a single core.
fn strip_count(width: u32, height: u32, len: usize) -> usize {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(len) {
        return 1;
    }
    if (width as usize) * (height as usize) < PARALLEL_MIN_PIXELS {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    cores
        .min(MAX_STRIPS)
        .min(len.div_ceil(MIN_STRIP_BYTES))
        .min(height as usize)
        .max(1)
}

/// Encode with exactly `strips` strips (1 or more). Public for tests and benchmarks.
#[doc(hidden)]
pub fn encode_rgba_strips(pixels: &[u8], width: u32, height: u32, strips: usize) -> Vec<u8> {
    let row = width as usize * 4;
    let rows = height as usize;
    debug_assert_eq!(pixels.len(), row * rows);
    let strips = strips.clamp(1, rows);
    let per = rows.div_ceil(strips);
    let ranges: Vec<(usize, usize)> = (0..rows)
        .step_by(per)
        .map(|start| (start, (start + per).min(rows)))
        .collect();

    let coded: Vec<StripBits> = if ranges.len() == 1 {
        vec![code_strip(pixels, row, 0, rows)]
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = ranges[1..]
                .iter()
                .map(|&(a, b)| scope.spawn(move || code_strip(pixels, row, a, b)))
                .collect();
            let (a, b) = ranges[0];
            let mut out = vec![code_strip(pixels, row, a, b)];
            out.extend(handles.into_iter().map(|h| h.join().expect("PNG strip")));
            out
        })
    };

    let stream_len = (row + 1) * rows;
    let total_bytes: usize = coded.iter().map(|s| s.bytes.len()).sum();
    let mut bits = BitWriter::with_capacity(total_bytes + 64);
    bits.out.extend_from_slice(&HEADER[..53]);
    bits.write_bits(u64::from(HEADER[53]), 5);
    let mut adler = 1u32;
    // Consume the strips so each one is freed as soon as it is merged.
    for strip in coded {
        bits.append(&strip);
        adler = adler32_combine(adler, strip.adler, strip.stream_len as u64);
    }
    bits.write_bits(u64::from(HUFFMAN_CODES[256]), HUFFMAN_LENGTHS[256]);
    let mut zlib = bits.finish();
    zlib.extend_from_slice(&adler.to_be_bytes());

    if zlib.len() > stored_size(stream_len) {
        zlib = stored_zlib(pixels, row, rows);
    }
    wrap_png(width, height, &zlib)
}

struct StripBits {
    /// Whole 64-bit words of coded bits, little endian.
    bytes: Vec<u8>,
    /// Bits not yet filling a word.
    tail: u64,
    tail_bits: u8,
    adler: u32,
    stream_len: usize,
}

fn code_strip(pixels: &[u8], row: usize, first: usize, end: usize) -> StripBits {
    let raw = &pixels[first * row..end * row];
    // Screenshots deflate about 10:1; reserving a third of the raw size per
    // strip doubled the encode's peak memory. The buffer grows if needed.
    let mut bits = BitWriter::with_capacity(raw.len() / 16 + 64);
    let mut adler = simd_adler32::Adler32::new();
    let zero = vec![0u8; row];
    let mut prev: &[u8] = if first == 0 {
        &zero
    } else {
        &pixels[(first - 1) * row..first * row]
    };
    let mut current = vec![0u8; row + 1];
    for line in raw.chunks_exact(row) {
        let kind = adaptive_filter(prev, line, &mut current[1..]);
        current[0] = kind;
        adler.write(&current);
        bits.code_data(&current);
        prev = line;
    }
    StripBits {
        bytes: bits.out,
        tail: bits.buffer,
        tail_bits: bits.nbits,
        adler: adler.finish(),
        stream_len: (row + 1) * (end - first),
    }
}

fn wrap_png(width: u32, height: u32, zlib: &[u8]) -> Vec<u8> {
    const MAX_IDAT: usize = (u32::MAX >> 1) as usize;
    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    chunk(&mut png, b"IHDR", &ihdr);
    for part in zlib.chunks(MAX_IDAT) {
        chunk(&mut png, b"IDAT", part);
    }
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    png.extend_from_slice(&crc.finalize().to_be_bytes());
}

/// Size of fdeflate's stored-only stream, the threshold png compares against.
fn stored_size(raw: usize) -> usize {
    let max = u16::MAX as usize;
    (raw.saturating_sub(1) / max) * (max + 5) + (raw % max + 5) + 6
}

/// fdeflate's `StoredOnlyCompressor` output for unfiltered rows (filter byte 0).
fn stored_zlib(pixels: &[u8], row: usize, rows: usize) -> Vec<u8> {
    let mut stream = Vec::with_capacity((row + 1) * rows);
    for line in pixels.chunks_exact(row) {
        stream.push(0);
        stream.extend_from_slice(line);
    }
    let mut adler = simd_adler32::Adler32::new();
    adler.write(&stream);
    let max = u16::MAX as usize;
    let mut out = Vec::with_capacity(stream.len() + stream.len() / max * 5 + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    // A block is closed only when more data follows a full one, so the last
    // block may be full and an empty stream still gets one empty final block.
    let blocks = stream.len().saturating_sub(1) / max + 1;
    for (i, start) in (0..blocks).map(|i| (i, i * max)) {
        let block = &stream[start..(start + max).min(stream.len())];
        let size = block.len() as u16;
        out.push(u8::from(i + 1 == blocks));
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(!size).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler.finish().to_be_bytes());
    out
}

/// zlib's `adler32_combine`: the checksum of A followed by B from both parts.
fn adler32_combine(a: u32, b: u32, len_b: u64) -> u32 {
    const BASE: u64 = 65_521;
    let rem = len_b % BASE;
    let a_lo = u64::from(a & 0xffff);
    let a_hi = u64::from(a >> 16);
    let b_lo = u64::from(b & 0xffff);
    let b_hi = u64::from(b >> 16);
    let lo = (a_lo + b_lo + BASE - 1) % BASE;
    let hi = (rem * a_lo % BASE + a_hi + b_hi + BASE - rem) % BASE;
    (lo | (hi << 16)) as u32
}

/// png's adaptive filter: try Up, Sub, Avg, Paeth in that order, keep the
/// lowest sum of absolute signed bytes (later wins ties), stop at zero cost.
fn adaptive_filter(previous: &[u8], current: &[u8], output: &mut [u8]) -> u8 {
    const UP: u8 = 2;
    const SUB: u8 = 1;
    const AVG: u8 = 3;
    const PAETH: u8 = 4;
    let mut min_cost = u64::MAX;
    let mut choice = 0u8;
    for kind in [UP, SUB, AVG, PAETH] {
        filter_row(kind, previous, current, output);
        let cost = sum_abs(output);
        if cost <= min_cost {
            min_cost = cost;
            choice = kind;
            if cost == 0 {
                return choice;
            }
        }
    }
    if choice != PAETH {
        filter_row(choice, previous, current, output);
    }
    choice
}

const BPP: usize = 4;

fn filter_row(kind: u8, previous: &[u8], current: &[u8], output: &mut [u8]) {
    let len = current.len();
    match kind {
        1 => {
            output[..BPP].copy_from_slice(&current[..BPP]);
            for ((out, &cur), &left) in output[BPP..]
                .iter_mut()
                .zip(&current[BPP..])
                .zip(&current[..len - BPP])
            {
                *out = cur.wrapping_sub(left);
            }
        }
        2 => {
            for ((out, &cur), &up) in output.iter_mut().zip(current).zip(previous) {
                *out = cur.wrapping_sub(up);
            }
        }
        3 => {
            for i in 0..BPP {
                output[i] = current[i].wrapping_sub(previous[i] / 2);
            }
            for (((out, &cur), &left), &up) in output[BPP..]
                .iter_mut()
                .zip(&current[BPP..])
                .zip(&current[..len - BPP])
                .zip(&previous[BPP..])
            {
                *out = cur.wrapping_sub((left & up) + ((left ^ up) >> 1));
            }
        }
        _ => {
            for i in 0..BPP {
                output[i] = current[i].wrapping_sub(paeth(0, previous[i], 0));
            }
            for ((((out, &cur), &a), &b), &c) in output[BPP..]
                .iter_mut()
                .zip(&current[BPP..])
                .zip(&current[..len - BPP])
                .zip(&previous[BPP..])
                .zip(&previous[..len - BPP])
            {
                *out = cur.wrapping_sub(paeth(a, b, c));
            }
        }
    }
}

#[inline(always)]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let pa = b.max(c) - c.min(b);
    let pb = a.max(c) - c.min(a);
    let pc = if (a < c) == (c < b) {
        pa.max(pb) - pa.min(pb)
    } else {
        255
    };
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn sum_abs(buf: &[u8]) -> u64 {
    let mut chunks = buf.chunks_exact(32);
    let mut sum = 0u64;
    for chunk in &mut chunks {
        let mut acc = 0u64;
        for &b in chunk {
            acc += u64::from((b as i8).unsigned_abs());
        }
        sum = sum.saturating_add(acc);
    }
    let mut acc = 0u64;
    for &b in chunks.remainder() {
        acc += u64::from((b as i8).unsigned_abs());
    }
    sum.saturating_add(acc)
}

struct BitWriter {
    out: Vec<u8>,
    buffer: u64,
    nbits: u8,
}

impl BitWriter {
    fn with_capacity(bytes: usize) -> Self {
        Self {
            out: Vec::with_capacity(bytes),
            buffer: 0,
            nbits: 0,
        }
    }

    #[inline(always)]
    fn write_bits(&mut self, bits: u64, nbits: u8) {
        debug_assert!(nbits <= 64);
        self.buffer |= bits << self.nbits;
        self.nbits += nbits;
        if self.nbits >= 64 {
            self.out.extend_from_slice(&self.buffer.to_le_bytes());
            self.nbits -= 64;
            self.buffer = bits.checked_shr(u32::from(nbits - self.nbits)).unwrap_or(0);
        }
    }

    /// Splice another writer's bits after ours.
    fn append(&mut self, strip: &StripBits) {
        debug_assert_eq!(strip.bytes.len() % 8, 0);
        if self.nbits == 0 {
            self.out.extend_from_slice(&strip.bytes);
        } else {
            for word in strip.bytes.chunks_exact(8) {
                self.write_bits(u64::from_le_bytes(word.try_into().unwrap()), 64);
            }
        }
        if strip.tail_bits > 0 {
            self.write_bits(strip.tail, strip.tail_bits);
        }
    }

    /// Pad to a byte boundary and return the bytes.
    fn finish(mut self) -> Vec<u8> {
        if !self.nbits.is_multiple_of(8) {
            self.write_bits(0, 8 - self.nbits % 8);
        }
        let bytes = self.nbits as usize / 8;
        self.out
            .extend_from_slice(&self.buffer.to_le_bytes()[..bytes]);
        self.out
    }

    fn write_run(&mut self, mut run: u32) {
        self.write_bits(u64::from(HUFFMAN_CODES[0]), HUFFMAN_LENGTHS[0]);
        run -= 1;
        while run >= 258 {
            self.write_bits(u64::from(HUFFMAN_CODES[285]), HUFFMAN_LENGTHS[285] + 1);
            run -= 258;
        }
        if run > 4 {
            let sym = LENGTH_TO_SYMBOL[run as usize - 3] as usize;
            self.write_bits(u64::from(HUFFMAN_CODES[sym]), HUFFMAN_LENGTHS[sym]);
            let len_extra = LENGTH_TO_LEN_EXTRA[run as usize - 3];
            let extra = u64::from((run - 3) & BITMASKS[len_extra as usize]);
            self.write_bits(extra, len_extra + 1);
        } else {
            self.write_bits(0, run as u8 * HUFFMAN_LENGTHS[0]);
        }
    }

    #[inline(always)]
    fn literal(&mut self, b: u8) {
        self.write_bits(
            u64::from(HUFFMAN_CODES[b as usize]),
            HUFFMAN_LENGTHS[b as usize],
        );
    }

    /// fdeflate `Compressor::write_data`: literals, plus distance-1 runs of zeros.
    fn code_data(&mut self, data: &[u8]) {
        let mut run = 0u32;
        let mut chunks = data.chunks_exact(8);
        for chunk in &mut chunks {
            let ichunk = u64::from_le_bytes(chunk.try_into().unwrap());
            if ichunk == 0 {
                run += 8;
                continue;
            } else if run > 0 {
                let run_extra = ichunk.trailing_zeros() / 8;
                self.write_run(run + run_extra);
                run = 0;
                if run_extra > 0 {
                    run = ichunk.leading_zeros() / 8;
                    for &b in &chunk[run_extra as usize..8 - run as usize] {
                        self.literal(b);
                    }
                    continue;
                }
            }
            let run_start = ichunk.leading_zeros() / 8;
            if run_start > 0 {
                for &b in &chunk[..8 - run_start as usize] {
                    self.literal(b);
                }
                run = run_start;
                continue;
            }
            let c = |i: usize| u64::from(HUFFMAN_CODES[chunk[i] as usize]);
            let n = |i: usize| HUFFMAN_LENGTHS[chunk[i] as usize];
            let (n0, n1, n2, n3) = (n(0), n(1), n(2), n(3));
            let bits = c(0) | (c(1) << n0) | (c(2) << (n0 + n1)) | (c(3) << (n0 + n1 + n2));
            self.write_bits(bits, n0 + n1 + n2 + n3);
            let (n4, n5, n6, n7) = (n(4), n(5), n(6), n(7));
            let bits = c(4) | (c(5) << n4) | (c(6) << (n4 + n5)) | (c(7) << (n4 + n5 + n6));
            self.write_bits(bits, n4 + n5 + n6 + n7);
        }
        if run > 0 {
            self.write_run(run);
        }
        for &b in chunks.remainder() {
            self.literal(b);
        }
    }
}

/// zlib header (0x78 0x01) and fdeflate's dynamic-block header: 53 bytes and 5 bits.
const HEADER: [u8; 54] = [
    120, 1, 237, 192, 3, 160, 36, 89, 150, 198, 241, 255, 119, 238, 141, 200, 204, 167, 114, 75,
    99, 174, 109, 219, 182, 109, 219, 182, 109, 219, 182, 109, 105, 140, 158, 150, 74, 175, 158,
    50, 51, 34, 238, 249, 118, 183, 106, 122, 166, 135, 59, 107, 213, 15,
];

/// fdeflate's fixed code lengths, tuned for filtered PNG rows.
const HUFFMAN_LENGTHS: [u8; 286] = [
    2, 3, 4, 5, 5, 6, 6, 7, 7, 7, 8, 8, 8, 8, 8, 9, 9, 9, 9, 9, 9, 9, 10, 10, 10, 10, 10, 10, 10,
    10, 10, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 11, 11, 11, 11, 11, 11, 11,
    11, 11, 11, 10, 11, 10, 10, 10, 10, 10, 10, 10, 10, 10, 9, 9, 9, 9, 9, 8, 9, 8, 8, 8, 8, 8, 7,
    7, 7, 6, 6, 6, 5, 4, 3, 12, 12, 12, 9, 9, 11, 10, 11, 11, 10, 11, 11, 11, 11, 11, 11, 12, 11,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 9,
];

const HUFFMAN_CODES: [u16; 286] = compute_codes(&HUFFMAN_LENGTHS);

/// Canonical Huffman codes, bit-reversed for LSB-first output.
const fn compute_codes(lengths: &[u8; 286]) -> [u16; 286] {
    let mut codes = [0u16; 286];
    let mut code = 0u32;
    let mut len = 1;
    while len <= 16 {
        let mut i = 0;
        while i < lengths.len() {
            if lengths[i] == len {
                codes[i] = (code as u16).reverse_bits() >> (16 - len);
                code += 1;
            }
            i += 1;
        }
        code <<= 1;
        len += 1;
    }
    assert!(code == 2 << 16, "HUFFMAN_LENGTHS is not a complete code");
    codes
}

/// Deflate length symbol for match length `i + 3`.
const LENGTH_TO_SYMBOL: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = length_symbol(i as u32 + 3);
        i += 1;
    }
    t
};

/// Extra bits for match length `i + 3`.
const LENGTH_TO_LEN_EXTRA: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = LEN_SYM_EXTRA[(LENGTH_TO_SYMBOL[i] - 257) as usize];
        i += 1;
    }
    t
};

const LEN_SYM_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_SYM_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

const fn length_symbol(len: u32) -> u16 {
    let mut s = 28;
    while LEN_SYM_BASE[s] > len {
        s -= 1;
    }
    257 + s as u16
}

const BITMASKS: [u32; 17] = [
    0x0000, 0x0001, 0x0003, 0x0007, 0x000F, 0x001F, 0x003F, 0x007F, 0x00FF, 0x01FF, 0x03FF, 0x07FF,
    0x0FFF, 0x1FFF, 0x3FFF, 0x7FFF, 0xFFFF,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn xorshift(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    fn random(w: u32, h: u32, seed: u32) -> Vec<u8> {
        let mut s = seed | 1;
        (0..w * h * 4).map(|_| xorshift(&mut s) as u8).collect()
    }

    /// Flat panels, text-like ink, gradients, a noisy photo band and
    /// transparent margins: what screenshots contain.
    fn screenshot(w: u32, h: u32) -> Vec<u8> {
        let mut s = 0x9e37_79b9u32;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = xorshift(&mut s);
                let p = if x < 3 || y < 2 {
                    [0, 0, 0, 0]
                } else if (y / 37) % 5 == 3 {
                    [(x * 255 / w.max(1)) as u8, (y % 256) as u8, 128, 255]
                } else if (y / 53) % 7 == 6 {
                    [(n & 255) as u8 | 64, (n >> 8) as u8 & 127, 90, 255]
                } else if (x * 7 + y * 13) % 29 == 0 || (x / 3 + y / 5) % 17 == 0 {
                    [30, 30, 34, 255]
                } else {
                    [243, 243, 245, 255]
                };
                px.extend_from_slice(&p);
            }
        }
        px
    }

    fn decode_png_crate(bytes: &[u8]) -> Vec<u8> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        buf.truncate(info.buffer_size());
        buf
    }

    fn check(pixels: &[u8], w: u32, h: u32, strips: usize) {
        let serial = encode_rgba_serial(pixels, w, h).unwrap();
        let parallel = encode_rgba_strips(pixels, w, h, strips);
        assert!(
            parallel == serial,
            "{w}x{h} with {strips} strips differs from the serial encoder"
        );
        assert_eq!(decode_png_crate(&parallel), pixels, "{w}x{h} png decode");
        let decoded = image::load_from_memory_with_format(&parallel, image::ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(decoded.as_raw(), pixels, "{w}x{h} image decode");
    }

    #[test]
    fn a_mismatched_buffer_is_an_error_not_a_panic() {
        // Large enough for the strip path, one pixel short or long.
        let (w, h) = (1024, 1024);
        let px = screenshot(w, h);
        assert!(encode_rgba_fast(&px[4..], w, h).is_err());
        let mut long = px.clone();
        long.extend_from_slice(&[0; 4]);
        assert!(encode_rgba_fast(&long, w, h).is_err());
        assert!(encode_rgba_fast(&px, w, h).is_ok());
    }

    #[test]
    fn every_small_size_matches_the_serial_encoder_byte_for_byte() {
        for w in 1..=19 {
            for h in 1..=9 {
                let mut px = screenshot(w, h);
                check(&px, w, h, 1);
                check(&px, w, h, 3);
                check(&px, w, h, h as usize);
                px = random(w, h, w * 31 + h);
                check(&px, w, h, 2);
            }
        }
    }

    #[test]
    fn odd_widths_and_strip_counts_match_byte_for_byte() {
        for (i, &(w, h)) in [(1, 300), (257, 129), (613, 347), (1001, 77), (333, 1000)]
            .iter()
            .enumerate()
        {
            let shot = screenshot(w, h);
            let noise = random(w, h, i as u32 + 7);
            for strips in [1, 2, 5, 16] {
                check(&shot, w, h, strips);
                check(&noise, w, h, strips);
            }
        }
    }

    #[test]
    fn long_zero_runs_and_flat_images_match() {
        for (w, h) in [(1, 1), (64, 64), (700, 300), (2, 5000)] {
            let flat = vec![0u8; (w * h * 4) as usize];
            check(&flat, w, h, 4);
            let white = vec![255u8; (w * h * 4) as usize];
            check(&white, w, h, 4);
        }
    }

    #[test]
    fn four_k_and_eight_k_match_byte_for_byte() {
        for (w, h) in [(3840, 2160), (7680, 4320)] {
            let px = screenshot(w, h);
            let parallel = encode_rgba_fast(&px, w, h).unwrap();
            assert!(
                parallel == encode_rgba_serial(&px, w, h).unwrap(),
                "{w}x{h}"
            );
            assert_eq!(decode_png_crate(&parallel), px, "{w}x{h}");
        }
        let noise = random(3840, 2160, 99);
        let parallel = encode_rgba_fast(&noise, 3840, 2160).unwrap();
        assert!(parallel == encode_rgba_serial(&noise, 3840, 2160).unwrap());
    }

    #[test]
    fn output_is_plain_rgba_png_with_only_ihdr_idat_iend() {
        let px = screenshot(900, 600);
        let png = encode_rgba_strips(&px, 900, 600, 6);
        let mut rest = &png[8..];
        let mut kinds = Vec::new();
        while !rest.is_empty() {
            let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            kinds.push(rest[4..8].to_vec());
            rest = &rest[len + 12..];
        }
        assert_eq!(
            kinds,
            [b"IHDR".to_vec(), b"IDAT".to_vec(), b"IEND".to_vec()]
        );
    }

    #[test]
    fn mismatched_or_empty_buffers_take_the_serial_encoder() {
        assert_eq!(strip_count(2, 1, 7), 1);
        assert_eq!(strip_count(0, 5, 0), 1);
    }

    /// Save, auto-save and upload used `PngEncoder::new` / `ImageFormat::Png`;
    /// image 0.25 defaults those to the same Fast + Adaptive preset, so they
    /// keep writing identical files after switching to this encoder.
    #[test]
    fn image_default_png_settings_are_this_preset() {
        use image::ImageEncoder;
        let px = screenshot(1100, 700);
        let mut default = Vec::new();
        image::codecs::png::PngEncoder::new(&mut default)
            .write_image(&px, 1100, 700, image::ExtendedColorType::Rgba8)
            .unwrap();
        let mut format = Vec::new();
        image::RgbaImage::from_raw(1100, 700, px.clone())
            .unwrap()
            .write_to(
                &mut std::io::Cursor::new(&mut format),
                image::ImageFormat::Png,
            )
            .unwrap();
        let parallel = encode_rgba_strips(&px, 1100, 700, 7);
        assert!(default == parallel);
        assert!(format == parallel);
    }

    #[test]
    fn adler_combine_matches_a_single_pass() {
        let data = random(97, 13, 5);
        for split in [0, 1, 100, 4000, data.len()] {
            let mut a = simd_adler32::Adler32::new();
            a.write(&data[..split]);
            let mut b = simd_adler32::Adler32::new();
            b.write(&data[split..]);
            let mut whole = simd_adler32::Adler32::new();
            whole.write(&data);
            assert_eq!(
                adler32_combine(a.finish(), b.finish(), (data.len() - split) as u64),
                whole.finish()
            );
        }
    }
}
