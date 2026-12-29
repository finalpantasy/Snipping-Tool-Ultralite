//! Lossless packed BGRX screen frames. No color conversion or quantization.
use flate2::{Compress, Compression, FlushCompress};
use std::io;

mod mkv;
mod motion;
pub use mkv::Matroska;
use motion::{Block, Search};

pub const TILE: usize = 16;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn screen(w: usize, h: usize) -> Self {
        Self { x: 0, y: 0, w, h }
    }
}

pub fn valid_dimensions(w: usize, h: usize) -> bool {
    (1..=16384).contains(&w) && (1..=16384).contains(&h) && w * h <= 8192 * 4320
}

impl Rect {
    fn fits(self, w: usize, h: usize) -> bool {
        self.x <= w
            && self.y <= h
            && self.w <= w - self.x
            && self.h <= h - self.y
            && self.x.is_multiple_of(TILE)
            && self.y.is_multiple_of(TILE)
            && (self.w.is_multiple_of(TILE) || self.x + self.w == w)
            && (self.h.is_multiple_of(TILE) || self.y + self.h == h)
    }
}

/// A keyframe is tightly packed. A delta supplies the last full image plus
/// a packed tile-aligned patch, clipped at the right and bottom screen edges.
pub enum Frame<'a> {
    Key(&'a [u8]),
    Delta {
        previous: &'a [u8],
        area: Rect,
        pixels: &'a [u8],
    },
}

/// A queued delta contains only motion vectors and XOR patches. Keyframes
/// are passed directly to the compressor from an owned surface.
#[derive(Default)]
pub struct Job {
    raw: Vec<u8>,
}
impl Job {
    /// The only way to leave a zero-filled table and no residuals is for
    /// every tile to match the pixels at the same position exactly.
    pub fn is_repeat(&self) -> bool {
        !self.raw.is_empty() && self.raw.iter().all(|&byte| byte == 0)
    }
    pub fn charge(&self) -> usize {
        self.raw.len()
    }
    pub fn capacity(&self) -> usize {
        self.raw.capacity()
    }
}

pub struct Differ {
    w: usize,
    h: usize,
    search: Search,
    started: bool,
}

impl Differ {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            search: Search::default(),
            started: false,
        }
    }
    /// Avoid both a large scratch allocation and a frame full of tiled
    /// residuals when most pixels changed. In that case a new scanline-
    /// ordered keyframe gives DEFLATE more repeated spans to reuse.
    pub fn delta_budget(&self) -> usize {
        self.w
            .saturating_mul(self.h)
            .saturating_mul(3)
            .clamp(64 * 1024, 6 * 1024 * 1024)
    }
    pub fn key(&mut self, pixels: &[u8]) -> io::Result<()> {
        if !valid_dimensions(self.w, self.h) || pixels.len() != self.w * self.h * 4 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid BGRX keyframe",
            ));
        }
        self.started = true;
        self.search = Search::default();
        Ok(())
    }
    pub fn delta(
        &mut self,
        previous: &[u8],
        area: Rect,
        pixels: &[u8],
        job: &mut Job,
    ) -> io::Result<()> {
        self.delta_bounded(previous, area, pixels, job, usize::MAX)
            .map(|_| ())
    }

    /// Return false if a delta would exceed the scratch budget. The caller
    /// must encode a complete keyframe instead. No partial job may be used.
    pub fn delta_bounded(
        &mut self,
        previous: &[u8],
        area: Rect,
        pixels: &[u8],
        job: &mut Job,
        max_bytes: usize,
    ) -> io::Result<bool> {
        if !self.started
            || previous.len() != self.w * self.h * 4
            || !area.fits(self.w, self.h)
            || pixels.len() != area.w * area.h * 4
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid BGRX reference or patch",
            ));
        }
        if self.blocks(previous, area, pixels, &mut job.raw, max_bytes) {
            Ok(true)
        } else {
            job.raw.clear();
            self.started = false;
            Ok(false)
        }
    }

    /// Compute a bounded delta before updating any part of its reference.
    /// If it would exceed the budget, leave the image intact for a new key.
    pub fn update_patch(
        &mut self,
        previous: &mut [u8],
        area: Rect,
        pixels: &[u8],
        job: &mut Job,
    ) -> io::Result<bool> {
        if !self.delta_bounded(previous, area, pixels, job, self.delta_budget())? {
            return Ok(false);
        }

        // A tile with two zero bytes in the motion table is an exact copy
        // in place. Skip unchanged bands and the untouched ends of each row.
        let columns = self.w.div_ceil(TILE);
        let tiles = area.w.div_ceil(TILE);
        for dy in (0..area.h).step_by(TILE) {
            let start = 2 * ((area.y + dy) / TILE * columns + area.x / TILE);
            let row = job.raw[start..start + 2 * tiles].as_chunks::<2>().0;
            let changed = |v: &[u8; 2]| *v != [0, 0];
            let Some(first) = row.iter().position(changed) else {
                continue;
            };
            let last = row.iter().rposition(changed).unwrap();
            let left = first * TILE;
            let end = ((last + 1) * TILE).min(area.w);
            let n = (end - left) * 4;
            for line in dy..(dy + TILE).min(area.h) {
                let dst = ((area.y + line) * self.w + area.x + left) * 4;
                let src = (line * area.w + left) * 4;
                previous[dst..dst + n].copy_from_slice(&pixels[src..src + n]);
            }
        }
        Ok(true)
    }

    fn blocks(
        &mut self,
        previous: &[u8],
        area: Rect,
        pixels: &[u8],
        delta: &mut Vec<u8>,
        max_bytes: usize,
    ) -> bool {
        // A padded raster of (dx*2 + xor_present, dy*2), followed by just
        // the residuals whose low bit is set, in the same raster order.
        let cols = self.w.div_ceil(TILE);
        let search = &mut self.search;
        search.misses = 0;
        delta.clear();
        let table = (2 * cols * self.h.div_ceil(TILE)).next_multiple_of(4);
        if table > max_bytes {
            return false;
        }
        delta.resize(table, 0);
        for y in (area.y..area.y + area.h).step_by(TILE) {
            // A full-width band needs one comparison. A packed patch needs
            // one per scanline. Prefer the same position when a blank band
            // also matches an old scroll vector, so idle frames stay idle.
            let rows = (self.h - y).min(TILE);
            let matches = |sy: usize| {
                let stride = area.w * 4;
                let dst = (y - area.y) * stride;
                let src = (sy * self.w + area.x) * 4;
                if area.w == self.w {
                    let n = rows * stride;
                    pixels[dst..dst + n] == previous[src..src + n]
                } else {
                    (0..rows).all(|r| {
                        let d = dst + r * stride;
                        let s = src + r * self.w * 4;
                        pixels[d..d + stride] == previous[s..s + stride]
                    })
                }
            };
            if matches(y) {
                continue;
            }
            let mv = search.predicted;
            let sy = y.wrapping_add_signed(mv.1 as isize);
            if mv.0 == 0 && mv.1 != 0 && sy <= self.h - rows && matches(sy) {
                let idx = ((y / TILE) * cols + area.x / TILE) * 2;
                for p in delta[idx..idx + area.w.div_ceil(TILE) * 2]
                    .as_chunks_mut::<2>()
                    .0
                {
                    p[1] = (mv.1 as u8) << 1;
                }
                continue;
            }
            for x in (area.x..area.x + area.w).step_by(TILE) {
                let off = ((y - area.y) * area.w + (x - area.x)) * 4;
                let idx = 2 * ((y / TILE) * cols + x / TILE);
                let block = Block {
                    screen: Rect::screen(self.w, self.h),
                    tile: Rect {
                        x,
                        y,
                        w: (self.w - x).min(TILE),
                        h: (self.h - y).min(TILE),
                    },
                    previous,
                    pixels: &pixels[off..],
                    stride: area.w * 4,
                };
                let (mv, residual) = search.lookup(&block);
                delta[idx] = ((mv.0 as u8) << 1) | u8::from(residual.is_some());
                delta[idx + 1] = (mv.1 as u8) << 1;
                if let Some(offset) = residual {
                    if delta.len() + block.tile.w * block.tile.h * 4 > max_bytes {
                        return false;
                    }
                    block.residual(delta, offset);
                }
            }
        }
        true
    }
}

// Large noisy pictures otherwise spend most of a second trying to save
// very little. Probe adjacent RGB channels at regular offsets. This only
// chooses the DEFLATE mode. It never changes or discards an input byte.
fn noisy(input: &[u8]) -> bool {
    if input.len() < 1024 * 1024 {
        return false;
    }
    let mut close = 0;
    let pairs = input.len() / 4 - 1;
    for n in 0..1024 {
        let i = ((n as u64 * pairs as u64 / 1024) as usize) * 4;
        for c in 0..3 {
            close += usize::from(input[i + c].abs_diff(input[i + c + 4]) < 16);
        }
        if close > 600 {
            return false;
        }
    }
    true
}

pub struct Compressor {
    z: Compress,
    packet: Vec<u8>,
}

impl Default for Compressor {
    fn default() -> Self {
        Self {
            z: Compress::new(Compression::new(5), true),
            packet: Vec::new(),
        }
    }
}

impl Compressor {
    pub fn key(&mut self, pixels: &[u8]) -> io::Result<&[u8]> {
        self.packet(pixels, true)
    }
    pub fn delta(&mut self, job: &Job) -> io::Result<&[u8]> {
        if job.raw.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty delta"));
        }
        self.packet(&job.raw, false)
    }
    fn packet(&mut self, input: &[u8], key: bool) -> io::Result<&[u8]> {
        self.packet.clear();
        if key {
            self.z.reset();
            self.packet
                .extend_from_slice(&[1, 0, 1, 1, 8, TILE as u8, TILE as u8]);
        } else {
            self.packet.push(0);
        }

        // Retain allocation and the DEFLATE dictionary between successive deltas.
        self.z
            .set_level(if noisy(input) {
                Compression::none()
            } else {
                // Level 5 retained the repeated text across large changes
                // at a small steady CPU cost on the mixed desktop test.
                Compression::new(5)
            })
            .map_err(io::Error::other)?;
        let mut left = input;
        loop {
            self.packet.reserve(left.len() + left.len() / 100 + 128);
            let before = self.z.total_in();
            self.z
                .compress_vec(left, &mut self.packet, FlushCompress::Sync)
                .map_err(io::Error::other)?;
            left = &left[(self.z.total_in() - before) as usize..];
            if left.is_empty() && self.packet.len() < self.packet.capacity() {
                return Ok(&self.packet);
            }
        }
    }
}

/// Synchronous facade for callers that supply their own images.
pub struct Encoder {
    differ: Differ,
    compressor: Compressor,
    job: Job,
}
impl Encoder {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            differ: Differ::new(w, h),
            compressor: Compressor::default(),
            job: Job::default(),
        }
    }
    pub fn encode(&mut self, frame: Frame<'_>) -> io::Result<&[u8]> {
        match frame {
            Frame::Key(pixels) => {
                self.differ.key(pixels)?;
                self.compressor.key(pixels)
            }
            Frame::Delta {
                previous,
                area,
                pixels,
            } => {
                // A full input can also be sent as a key. A packed partial
                // patch alone does not contain the rest of the picture.
                let limit = if area == Rect::screen(self.differ.w, self.differ.h) {
                    self.differ.delta_budget()
                } else {
                    usize::MAX
                };
                if self
                    .differ
                    .delta_bounded(previous, area, pixels, &mut self.job, limit)?
                {
                    self.compressor.delta(&self.job)
                } else {
                    self.differ.key(pixels)?;
                    self.compressor.key(pixels)
                }
            }
        }
    }
}
