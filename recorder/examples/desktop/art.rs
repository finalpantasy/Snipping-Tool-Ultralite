//! Deterministic test images. Only system fonts and this crate's source text.
use super::{EH, EW, H, W, X, Y};
use fontdue::{Font, FontSettings, Metrics};
use std::{cell::RefCell, collections::HashMap, fs, path::PathBuf};

pub struct Image {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

const INK: u32 = 0x1d2a41;
const MUTED: u32 = 0x637089;
const TEAL: u32 = 0x007766;
const PAPER: u32 = 0xfefefe;
const SIDE: u32 = 0x182637;
const MINT: u32 = 0x67e6bf;
const RULE: u32 = 0xdfe6ec;
const ACCENT: u32 = 0x4c45ba;
const LIGHT: u32 = 0xe7f7f2;

const UI: usize = 0;
const BOLD: usize = 1;
const MONO: usize = 2;
type Glyphs = HashMap<(usize, u16, char), (Metrics, Vec<u8>)>;

struct Text {
    fonts: Vec<Font>,
    cache: RefCell<Glyphs>,
}
impl Text {
    fn load() -> Self {
        let path = std::env::var_os("UL_FONT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/share/fonts/truetype/dejavu"));
        let fonts = [
            "DejaVuSans.ttf",
            "DejaVuSans-Bold.ttf",
            "DejaVuSansMono.ttf",
        ]
        .iter()
        .map(|f| {
            Font::from_bytes(
                fs::read(path.join(f)).expect("Set UL_FONT_DIR to the DejaVu font folder"),
                FontSettings::default(),
            )
            .unwrap()
        })
        .collect();
        Self {
            fonts,
            cache: RefCell::new(HashMap::new()),
        }
    }
    fn draw(&self, img: &mut Image, x: usize, y: usize, s: &str, font: usize, px: u16, color: u32) {
        let mut cx = x as f32;
        let mut cache = self.cache.borrow_mut();
        let fg = color.to_le_bytes();
        for ch in s.chars() {
            let (m, glyph) = cache
                .entry((font, px, ch))
                .or_insert_with(|| self.fonts[font].rasterize(ch, px as f32));
            let x0 = cx.round() as i32 + m.xmin;
            let y0 = y as i32 - m.ymin - m.height as i32;
            for dy in 0..m.height {
                let yy = (y0 + dy as i32) as usize;
                if yy >= img.h {
                    continue;
                }
                for dx in 0..m.width {
                    let xx = (x0 + dx as i32) as usize;
                    if xx >= img.w {
                        continue;
                    }
                    let a = glyph[dy * m.width + dx] as u16;
                    let pos = (yy * img.w + xx) * 4;
                    for (p, v) in img.data[pos..pos + 3].iter_mut().zip(fg) {
                        *p = ((a * v as u16 + (255 - a) * (*p as u16) + 127) / 255) as u8;
                    }
                }
            }
            cx += m.advance_width;
        }
    }
}

impl Image {
    pub fn new(w: usize, h: usize, bg: u32) -> Self {
        let mut out = Self {
            w,
            h,
            data: vec![0; w * h * 4],
        };
        out.rect(0, 0, w, h, bg);
        out
    }
    pub fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let b = color.to_le_bytes();
        assert!(x + w <= self.w && y + h <= self.h);
        for row in y..y + h {
            let start = (row * self.w + x) * 4;
            for p in self.data[start..start + w * 4].as_chunks_mut::<4>().0 {
                p.copy_from_slice(&b);
            }
        }
    }
    fn round(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, color: u32) {
        for j in 0..h {
            let d = r.saturating_sub(j.min(h - j - 1));
            let inset = r - ((r * r - d * d) as f64).sqrt() as usize;
            self.rect(x + inset, y + j, w - 2 * inset, 1, color);
        }
    }
    pub fn blit(
        &mut self,
        from: &Image,
        sx: usize,
        sy: usize,
        w: usize,
        h: usize,
        x: usize,
        y: usize,
    ) {
        for i in 0..h {
            let a = ((sy + i) * from.w + sx) * 4;
            let b = ((y + i) * self.w + x) * 4;
            self.data[b..b + w * 4].copy_from_slice(&from.data[a..a + w * 4]);
        }
    }
}

fn code(t: &Text, full: bool) -> Image {
    let (w, h) = if full { (W, H * 2) } else { (EW, EH * 2) };
    let mut img = Image::new(w, h, PAPER);
    let source = include_str!("../../src/motion.rs")
        .lines()
        .collect::<Vec<_>>();
    let ncols = if full { 2 } else { 1 };
    let step = 52;
    for column in 0..ncols {
        let start = column * w / ncols;
        img.rect(start, 0, 120, h, 0xf6f8fb);
        for row in 0..h / step {
            let line = (column * 45 + row) % source.len();
            let y = row * step + 38;
            t.draw(
                &mut img,
                start + 26,
                y,
                &format!("{:>3}", line + 1),
                MONO,
                27,
                0x8696aa,
            );
            let s = source[line];
            let mut x = start + 157;
            let is_comment = s.trim_start().starts_with("//");
            for word in s.split_inclusive(' ') {
                let color = if is_comment {
                    TEAL
                } else if matches!(
                    word.trim(),
                    "impl"
                        | "if"
                        | "else"
                        | "fn"
                        | "pub"
                        | "let"
                        | "for"
                        | "return"
                        | "struct"
                        | "use"
                ) {
                    ACCENT
                } else if word.contains("self.") {
                    0x125697
                } else if word.contains("usize") || word.contains("i8") {
                    0xac471e
                } else {
                    INK
                };
                if x + word.chars().count() * 19 > start + w / ncols - 14 {
                    break;
                }
                t.draw(&mut img, x, y, word, MONO, 31, color);
                x += word.chars().count() * 19;
            }
        }
    }
    img
}

pub const LINE: &str = "    let pixels = capture.read_frame(region)?;";
pub const CHAR: usize = 19;
pub const TAB: usize = 157;
pub const LINE_Y: usize = 4 * 52;

pub struct Art {
    pub background: Image,
    pub content: Image,
    pub popup: Image,
    pub typed: Image,
}
impl Art {
    pub fn make(full: bool) -> Self {
        let t = Text::load();
        let content = code(&t, full);
        let mut screen = Image::new(W, H, 0xe9eef3);
        screen.rect(0, 0, 668, H, SIDE);
        screen.round(76, 68, 100, 100, 24, MINT);
        t.draw(&mut screen, 90, 138, "UL", BOLD, 48, SIDE);
        t.draw(&mut screen, 212, 137, "UltraLite", BOLD, 61, PAPER);
        t.draw(&mut screen, 80, 299, "EXPLORER", BOLD, 27, 0x91a6b9);
        t.draw(&mut screen, 80, 398, "⌄   recorder", BOLD, 39, PAPER);
        for (i, file) in [
            "capture",
            "args.rs",
            "clock.rs",
            "lib.rs",
            "main.rs",
            "mkv.rs",
            "motion.rs",
            "record.rs",
        ]
        .iter()
        .enumerate()
        {
            let y = 490 + i * 95;
            if i == 6 {
                screen.round(48, y - 62, 570, 86, 16, 0x254958);
                screen.round(48, y - 62, 8, 86, 4, MINT);
            }
            t.draw(
                &mut screen,
                114,
                y,
                if i == 0 { ">" } else { "{}" },
                MONO,
                32,
                if i == 6 { MINT } else { 0x8facc5 },
            );
            t.draw(
                &mut screen,
                195,
                y,
                file,
                UI,
                36,
                if i == 6 { MINT } else { 0xecf2fb },
            );
        }
        screen.rect(78, 1265, 504, 2, 0x334b61);
        t.draw(&mut screen, 80, 1370, "OPEN EDITORS", BOLD, 27, 0x91a6b9);
        for (i, file) in ["motion.rs", "record.rs", "README.md"].iter().enumerate() {
            t.draw(
                &mut screen,
                84,
                1464 + 90 * i,
                &format!("›   {file}"),
                UI,
                35,
                0xd7e4f0,
            );
        }
        t.draw(
            &mut screen,
            80,
            1972,
            "●  Generated workspace",
            UI,
            33,
            MINT,
        );
        t.draw(&mut screen, 778, 123, "Snipping Tool UL", BOLD, 49, INK);
        t.draw(
            &mut screen,
            1310,
            123,
            "/    recorder    /    src",
            UI,
            44,
            MUTED,
        );
        screen.round(3102, 60, 620, 93, 45, 0xd6e2ea);
        t.draw(
            &mut screen,
            3164,
            120,
            "SYNTHETIC DESKTOP",
            BOLD,
            35,
            0x405b6b,
        );
        screen.round(746, 213, 2190, 1692, 35, PAPER);
        screen.rect(748, 335, 2186, 2, RULE);
        t.draw(&mut screen, 832, 299, "{}  motion.rs", MONO, 40, TEAL);
        t.draw(&mut screen, 1328, 299, "record.rs", MONO, 37, MUTED);
        t.draw(&mut screen, 1784, 299, "README.md", MONO, 37, MUTED);
        screen.rect(830, 331, 350, 7, TEAL);
        for i in 0..3 {
            screen.round(2680 + i * 48, 277, 16, 16, 8, MUTED);
        }
        screen.rect(833, 1798, 2016, 2, RULE);
        t.draw(
            &mut screen,
            836,
            1862,
            "Rust     •     UTF-8",
            UI,
            31,
            MUTED,
        );
        t.draw(&mut screen, 2500, 1862, "Spaces    4", MONO, 31, MUTED);
        screen.round(3010, 213, 742, 920, 35, PAPER);
        t.draw(&mut screen, 3080, 318, "Capture area", BOLD, 46, INK);
        screen.round(3082, 393, 596, 340, 18, SIDE);
        for row in 0..6 {
            for col in 0..11 {
                let main = (2..9).contains(&col) && (1..5).contains(&row);
                let color = if main {
                    if row == 2 || col == 3 {
                        MINT
                    } else {
                        0x36a993
                    }
                } else {
                    0x344a60
                };
                screen.round(3110 + col * 50, 424 + row * 48, 42, 40, 6, color);
            }
        }
        for (i, (label, value)) in [
            ("Size", "3840 × 2160"),
            ("Target", "60 fps"),
            ("Color", "RGB"),
        ]
        .iter()
        .enumerate()
        {
            let y = 842 + 97 * i;
            t.draw(&mut screen, 3084, y, label, UI, 36, MUTED);
            t.draw(&mut screen, 3390, y, value, BOLD, 36, INK);
        }
        screen.round(3010, 1194, 742, 711, 35, 0x174e4d);
        t.draw(&mut screen, 3080, 1308, "Motion blocks", BOLD, 46, PAPER);
        for (i, line) in [
            "A moving window can",
            "reuse pixels from its",
            "previous position.",
        ]
        .iter()
        .enumerate()
        {
            t.draw(&mut screen, 3084, 1410 + i * 62, line, UI, 41, 0xd3ebe7);
        }
        for i in 0..3 {
            screen.round(
                3100 + i * 136,
                1636 + i * 30,
                268,
                142,
                16,
                [0x2b7c72, 0x42aa94, MINT][i],
            );
            screen.rect(3124 + i * 136, 1664 + i * 30, 157, 9, 0x1b5350);
        }
        t.draw(
            &mut screen,
            758,
            2046,
            "editor   /   motion.rs",
            MONO,
            34,
            MUTED,
        );
        t.draw(
            &mut screen,
            3016,
            2046,
            "Screen recording test",
            UI,
            35,
            MUTED,
        );
        if !full {
            screen.blit(&content, 0, 0, EW, EH, X, Y);
        }
        let mut popup = Image::new(792, 444, 0x304359);
        popup.rect(3, 3, 786, 438, PAPER);
        popup.rect(3, 3, 786, 97, SIDE);
        t.draw(&mut popup, 46, 68, "Capture options", BOLD, 39, PAPER);
        t.draw(&mut popup, 703, 69, "×", UI, 44, MINT);
        t.draw(&mut popup, 48, 183, "Selection", UI, 36, MUTED);
        t.draw(&mut popup, 390, 183, "Entire screen", BOLD, 36, INK);
        t.draw(&mut popup, 48, 266, "Format", UI, 36, MUTED);
        t.draw(&mut popup, 390, 266, "Lossless MKV", BOLD, 36, TEAL);
        popup.round(500, 321, 243, 82, 14, TEAL);
        t.draw(&mut popup, 569, 375, "Done", BOLD, 35, PAPER);
        let mut typed = Image::new(LINE.len() * CHAR, 52, LIGHT);
        for (i, c) in LINE.chars().enumerate() {
            t.draw(&mut typed, i * CHAR, 38, &c.to_string(), MONO, 31, INK);
        }
        Self {
            background: screen,
            content,
            popup,
            typed,
        }
    }
}
