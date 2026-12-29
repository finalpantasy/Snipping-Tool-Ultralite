//! ZMBV permits integer translations in [-64, 63] on each axis.
//! A scroll or window drag usually has the same displacement across many tiles.
//! Learn it on a few tiles and verify it cheaply on their neighbors.
use crate::Rect;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Motion(pub i8, pub i8);

pub(super) struct Block<'a> {
    pub screen: Rect,
    pub tile: Rect,
    pub previous: &'a [u8],
    pub pixels: &'a [u8],
    pub stride: usize,
}

impl Block<'_> {
    #[inline]
    fn offset(&self, Motion(dx, dy): Motion) -> Option<usize> {
        let x = self.tile.x.wrapping_add_signed(dx as isize);
        let y = self.tile.y.wrapping_add_signed(dy as isize);
        if x > self.screen.w - self.tile.w || y > self.screen.h - self.tile.h {
            return None;
        }
        Some((y * self.screen.w + x) * 4)
    }

    #[inline]
    fn identical(&self, start: usize) -> bool {
        let n = self.tile.w * 4;
        let pitch = self.screen.w * 4;
        for r in 0..self.tile.h {
            let src = start + r * pitch;
            let dst = r * self.stride;
            if self.pixels[dst..dst + n] != self.previous[src..src + n] {
                return false;
            }
        }
        true
    }

    // A score chooses which reference to XOR. It can never suppress
    // a residual: only identical() can prove a copy is lossless.
    fn score(&self, start: usize) -> u8 {
        let mut equal = 0;
        for i in 0..4 {
            let y = (self.tile.h - 1) * i / 3;
            for j in 0..4 {
                let x = (self.tile.w - 1) * j / 3;
                let a = start + (y * self.screen.w + x) * 4;
                let b = y * self.stride + x * 4;
                equal += u8::from(self.pixels[b..b + 4] == self.previous[a..a + 4]);
            }
        }
        equal
    }

    pub fn residual(&self, out: &mut Vec<u8>, start: usize) {
        let n = self.tile.w * 4;
        out.reserve(n * self.tile.h);
        for r in 0..self.tile.h {
            let src = start + r * self.screen.w * 4;
            let dst = r * self.stride;
            out.extend(
                self.pixels[dst..dst + n]
                    .iter()
                    .zip(&self.previous[src..src + n])
                    .map(|(a, b)| a ^ b),
            );
        }
    }

    // Prefer a sample crossing a color boundary to limit false positives in
    // flat backgrounds. This sample only proposes candidates, never a match.
    fn anchor(&self) -> Option<(usize, usize)> {
        if self.tile.w < 2 {
            return None;
        }
        for y in 0..self.tile.h {
            let row = &self.pixels[y * self.stride..y * self.stride + self.tile.w * 4];
            for x in (0..row.len() - 4).step_by(4) {
                if row[x..x + 4] != row[x + 4..x + 8] {
                    return Some((x, y));
                }
            }
        }
        None
    }

    #[cold]
    fn find(&self, diagonal: bool) -> Option<Motion> {
        let (sx, sy) = self.anchor()?;
        let sample = sy * self.stride + sx;
        let needle = &self.pixels[sample..sample + 8];
        let mut hits = 0;
        let baseline = self.score(self.offset(Motion::default()).unwrap());
        let check = |dx: i8, dy: i8, hits: &mut usize| {
            let mv = Motion(dx, dy);
            let src = self.offset(mv)?;
            let at = src + sy * self.screen.w * 4 + sx;
            if &self.previous[at..at + 8] == needle {
                *hits += 1;
                if self.identical(src) || (baseline < 13 && self.score(src) >= 15) {
                    return Some(mv);
                }
            }
            None
        };
        // Scrolling is common. Try the axes before the more expensive 2-D search.
        for d in 1i8..=64 {
            let d2 = d.min(63);
            for (x, y) in [(0, d2), (0, -d), (d2, 0), (-d, 0)] {
                if let Some(m) = check(x, y, &mut hits) {
                    return Some(m);
                }
            }
        }
        if !diagonal || hits > 32 {
            return None;
        }
        for dy in -64..=63 {
            for dx in -64..=63 {
                if let Some(m) = check(dx, dy, &mut hits) {
                    return Some(m);
                }
            }
            if hits > 64 {
                break;
            }
        }
        None
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Search {
    pub predicted: Motion,
    history: [Motion; 6],
    pub misses: usize,
}

impl Search {
    fn remember(&mut self, mv: Motion) {
        if mv != self.predicted && mv != Motion::default() {
            // Keep the most recent different vectors at the front. Each
            // candidate is re-checked exactly before emitting a copy.
            let end = self
                .history
                .iter()
                .position(|&m| m == mv)
                .unwrap_or(self.history.len() - 1);
            self.history[..=end].rotate_right(1);
            self.history[0] = self.predicted;
            self.predicted = mv;
        }
    }

    /// Return a valid in-bounds vector and, if necessary, the offset from
    /// which its residual must be formed. Independent scrolling views and
    /// uneven source refresh rates often need several recent velocities.
    pub fn lookup(&mut self, b: &Block<'_>) -> (Motion, Option<usize>) {
        let stationary = Motion::default();
        let origin = (b.tile.y * b.screen.w + b.tile.x) * 4;
        if b.identical(origin) {
            return (stationary, None);
        }
        for mv in std::iter::once(self.predicted).chain(self.history) {
            if mv != stationary && b.offset(mv).is_some_and(|p| b.identical(p)) {
                self.remember(mv);
                return (mv, None);
            }
        }
        // Limit 2-D searches on a cut or a high-entropy source. Keep probing
        // farther into the picture to get past the newly exposed scroll edge.
        self.misses += 1;
        let diagonal =
            self.misses <= 8 || self.misses.is_multiple_of(67) || b.tile.x == crate::TILE * 2;
        // Probe multiple columns early even if the first few tiles are
        // newly exposed. Checking the two axes costs far less than a full
        // search and finds independent scrolls in adjacent windows.
        if diagonal || (self.misses <= 128 && self.misses.is_multiple_of(5)) {
            if let Some(mv) = b.find(diagonal) {
                self.remember(mv);
                let pos = b.offset(mv).unwrap();
                if b.identical(pos) {
                    return (mv, None);
                }
            }
        }
        let mut best = (stationary, origin);
        if self.predicted != stationary {
            let mut score = b.score(origin);
            for mv in std::iter::once(self.predicted).chain(self.history) {
                if score == 16 || mv == stationary {
                    break;
                }
                if let Some(pos) = b.offset(mv) {
                    let s = b.score(pos);
                    if s > score {
                        score = s;
                        best = (mv, pos);
                    }
                }
            }
        }
        (best.0, Some(best.1))
    }
}
