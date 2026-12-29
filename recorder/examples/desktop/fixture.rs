use super::art::{Art, Image, CHAR, LINE, LINE_Y, TAB};
use std::io::{self, Read, Write};
pub const W: usize = 3840;
pub const H: usize = 2160;
pub const X: usize = 832;
pub const Y: usize = 384;
pub const EW: usize = 2016;
pub const EH: usize = 1376;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Idle,
    Typing,
    Drag,
    Scroll,
    Full,
    Noise,
    Mixed,
}
impl Mode {
    pub fn parse(s: &str) -> Self {
        match s {
            "idle" => Self::Idle,
            "typing" => Self::Typing,
            "drag" => Self::Drag,
            "scroll" => Self::Scroll,
            "full" => Self::Full,
            "noise" => Self::Noise,
            "mixed" => Self::Mixed,
            _ => panic!("choose idle, typing, drag, scroll, full, noise or mixed"),
        }
    }
}

pub struct Scene {
    pub mode: Mode,
    pub hz: usize,
    pub art: Art,
}
#[derive(Copy, Clone)]
pub enum Paint {
    Idle,
    Typing(usize, usize),
    Drag(usize, usize),
    Scroll(usize),
}
pub fn stamp(n: usize) -> [u32; 3] {
    let id = n as u32 & 0xffffff;
    [id, id ^ 0xffffff, 0x314159]
}
pub const HIGHLIGHT: u32 = 0xe7f7f2;
pub const CURSOR: u32 = 0x007766;
pub const TYPING_HEIGHT: usize = 352;

fn triangle(n: usize, end: usize) -> usize {
    end - (n % (end * 2)).abs_diff(end)
}

impl Scene {
    pub fn new(mode: Mode, hz: usize) -> Self {
        let mut art = Art::make(matches!(mode, Mode::Full | Mode::Noise));
        if mode == Mode::Noise {
            // A deterministic high-entropy stress case. Preserve the gutter
            // reserved for the live sequence marker and its restoration.
            let mut state = 0xc0ffee_u32;
            for row in art.content.data.as_chunks_mut::<{ W * 4 }>().0 {
                for pixel in row[12..].as_chunks_mut::<4>().0 {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    *pixel = (state & 0xff_ffff).to_le_bytes();
                }
            }
        }
        Self { mode, hz, art }
    }
    pub fn area(&self) -> (usize, usize, usize, usize) {
        if matches!(self.mode, Mode::Full | Mode::Noise) {
            (0, 0, W, H)
        } else {
            (X, Y, EW, EH)
        }
    }
    pub fn paint(&self, step: usize) -> Paint {
        let t = step * 120 / self.hz;
        let (m, n) = if self.mode == Mode::Mixed {
            let phase = t % (12 * 120);
            if phase < 480 {
                (Mode::Typing, phase)
            } else if phase < 960 {
                (Mode::Drag, phase - 480)
            } else {
                (Mode::Scroll, phase - 960)
            }
        } else {
            (self.mode, t)
        };
        match m {
            Mode::Idle => Paint::Idle,
            Mode::Typing => {
                Paint::Typing((n / 10) % (LINE.len() + 1), triangle(n * 6, EW - 2 * TAB))
            }
            Mode::Drag => Paint::Drag(
                40 + triangle(n * 5, EW - self.art.popup.w - 80),
                40 + triangle(n * 3, EH - self.art.popup.h - 80),
            ),
            Mode::Scroll | Mode::Full => Paint::Scroll(triangle(n * 3, self.area().3)),
            Mode::Noise => Paint::Scroll((step * 167) % (H + 1)),
            Mode::Mixed => unreachable!(),
        }
    }
    /// Rebuild any complete expected frame directly from its source sequence
    /// number. No dependency on timing, previous captures or the encoder.
    pub(super) fn render(&self, step: usize, frame: &mut Image) {
        let (x, y, w, h) = self.area();
        let a = &self.art;
        if !matches!(self.mode, Mode::Full | Mode::Noise) {
            frame.blit(&a.background, 0, 0, W, H, 0, 0);
        }
        match self.paint(step) {
            Paint::Idle => {}
            Paint::Scroll(top) => frame.blit(&a.content, 0, top, w, h, x, y),
            Paint::Drag(dx, dy) => frame.blit(&a.popup, 0, 0, a.popup.w, a.popup.h, x + dx, y + dy),
            Paint::Typing(len, progress) => {
                frame.rect(x + 120, y + LINE_Y, w - 120, 52, HIGHLIGHT);
                frame.blit(&a.typed, 0, 0, len * CHAR, 52, x + TAB, y + LINE_Y);
                frame.rect(x + TAB + len * CHAR, y + LINE_Y + 3, 4, 46, CURSOR);
                frame.rect(x + TAB, y + LINE_Y + 50, progress, 2, CURSOR);
            }
        }
        for (i, color) in stamp(step).into_iter().enumerate() {
            frame.rect(x + i, y, 1, 1, color);
        }
    }
    pub fn raw(&self, count: usize) -> Result<()> {
        let mut frame = Image::new(W, H, 0);
        let mut out = io::stdout().lock();
        for n in 0..count {
            self.render(if self.mode == Mode::Idle { 0 } else { n }, &mut frame);
            out.write_all(&frame.data)?;
        }
        Ok(())
    }
    pub fn verify(&self, bgrx: bool, hd: bool) -> Result<()> {
        let mut frame = Image::new(W, H, 0);
        let (x, y, _, _) = self.area();
        let mut input = io::stdin().lock();
        let stride = if bgrx { 4 } else { 3 };
        let (left, top, w, h) = if hd { (x, y, 1920, 1080) } else { (0, 0, W, H) };
        let mut bytes = vec![0; w * h * stride];
        let mut previous = Image::new(W, H, 0);
        let mut frames = 0usize;
        let mut updates = 0usize;
        let mut last = 0;
        while input.read(&mut bytes[..1])? != 0 {
            input.read_exact(&mut bytes[1..])?;
            let at = ((y - top) * w + x - left) * stride;
            let id = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0]) as usize;
            assert!(id >= last, "source marker went backwards");
            last = id;
            self.render(id, &mut frame);
            for (dy, row) in bytes.chunks_exact(w * stride).enumerate() {
                let first = ((dy + top) * W + left) * 4;
                let expected = &frame.data[first..first + w * 4];
                if bgrx && row == expected {
                    continue;
                }
                for (dx, (a, b)) in row
                    .chunks_exact(stride)
                    .zip(expected.as_chunks::<4>().0)
                    .enumerate()
                {
                    if a[..3] != b[..3] {
                        return Err(format!(
                            "Frame {frames} id {id} at ({dx},{dy}) got {:?} expected {:?}",
                            &a[..3],
                            &b[..3]
                        )
                        .into());
                    }
                }
            }
            // The pictures have now matched, pixel for pixel. Exclude
            // the three marker pixels when counting real visual changes.
            frame.rect(x, y, 3, 1, 0);
            if frames == 0
                || (top..top + h).any(|row| {
                    let at = (row * W + left) * 4;
                    previous.data[at..at + w * 4] != frame.data[at..at + w * 4]
                })
            {
                updates += 1;
            }
            std::mem::swap(&mut frame, &mut previous);
            frames += 1;
        }
        assert!(frames > 0);
        println!("Verified {frames} frames, {} RGB bytes", frames * w * h * 3);
        println!("Visual updates {updates}");
        Ok(())
    }
}
