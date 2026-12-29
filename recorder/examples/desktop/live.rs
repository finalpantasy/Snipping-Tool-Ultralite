use super::{
    art::{Image, CHAR, LINE_Y, TAB},
    fixture::*,
    H, W,
};
use std::{
    env,
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};
use x11rb::{connection::Connection, protocol::xproto::*, rust_connection::RustConnection};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Display {
    c: RustConnection,
    root: u32,
    gc: u32,
}

impl Display {
    fn open() -> Result<Self> {
        if env::var("UL_TEST_DISPLAY")? != env::var("DISPLAY")?
            || !env::var("XAUTHORITY")?.contains("xvfb-run.")
        {
            return Err("Refusing any display except the private test Xvfb".into());
        }
        let (c, index) = x11rb::connect(None)?;
        let s = &c.setup().roots[index];
        if (s.width_in_pixels, s.height_in_pixels, s.root_depth) != (W as u16, H as u16, 24) {
            return Err("Expected 3840x2160x24".into());
        }
        let root = s.root;
        let gc = c.generate_id()?;
        c.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?
            .check()?;
        Ok(Self { c, root, gc })
    }
    fn upload(&self, img: &Image) -> Result<u32> {
        let id = self.c.generate_id()?;
        self.c
            .create_pixmap(24, id, self.root, img.w as u16, img.h as u16)?
            .check()?;
        let rows = 240 * 1024 / (img.w * 4);
        for y in (0..img.h).step_by(rows) {
            let h = (img.h - y).min(rows);
            self.c.put_image(
                ImageFormat::Z_PIXMAP,
                id,
                self.gc,
                img.w as u16,
                h as u16,
                0,
                y as i16,
                0,
                24,
                &img.data[y * img.w * 4..(y + h) * img.w * 4],
            )?;
        }
        self.sync()?;
        Ok(id)
    }
    fn fill(&self, id: u32, x: usize, y: usize, w: usize, h: usize, color: u32) -> Result<()> {
        if w == 0 {
            return Ok(());
        }
        self.c
            .change_gc(self.gc, &ChangeGCAux::new().foreground(color))?;
        self.c.poly_fill_rectangle(
            id,
            self.gc,
            &[Rectangle {
                x: x as i16,
                y: y as i16,
                width: w as u16,
                height: h as u16,
            }],
        )?;
        Ok(())
    }
    fn copy(
        &self,
        src: u32,
        dst: u32,
        sx: usize,
        sy: usize,
        w: usize,
        h: usize,
        x: usize,
        y: usize,
    ) -> Result<()> {
        if w == 0 {
            return Ok(());
        }
        self.c.copy_area(
            src, dst, self.gc, sx as i16, sy as i16, x as i16, y as i16, w as u16, h as u16,
        )?;
        Ok(())
    }
    fn sync(&self) -> Result<()> {
        self.c.get_input_focus()?.reply()?;
        while let Some(event) = self.c.poll_for_event()? {
            if let x11rb::protocol::Event::Error(err) = event {
                return Err(format!("X11: {err:?}").into());
            }
        }
        Ok(())
    }
}

pub fn run(scene: &Scene) -> Result<()> {
    let d = Display::open()?;
    let a = &scene.art;
    let background = d.upload(&a.background)?;
    let content = d.upload(&a.content)?;
    let popup = d.upload(&a.popup)?;
    let typed = d.upload(&a.typed)?;
    let stage = d.upload(&a.background)?;
    let (x, y, w, h) = scene.area();
    d.copy(background, d.root, 0, 0, W, H, 0, 0)?;
    let mut last = Paint::Idle;
    let mut n = 0;
    let mut paints = 0;
    let start = Instant::now();
    loop {
        let time = Duration::from_secs_f64(n as f64 / scene.hz as f64);
        thread::sleep(time.saturating_sub(start.elapsed()));
        n = n.max((start.elapsed().as_nanos() * scene.hz as u128 / 1_000_000_000) as usize);
        let paint = scene.paint(n);
        let (from, sx, sy, rows) = match paint {
            Paint::Idle => (stage, x, y, h),
            Paint::Typing(chars, progress) => {
                d.fill(stage, x + 120, y + LINE_Y, w - 120, 52, HIGHLIGHT)?;
                d.copy(typed, stage, 0, 0, chars * CHAR, 52, x + TAB, y + LINE_Y)?;
                d.fill(stage, x + TAB + chars * CHAR, y + LINE_Y + 3, 4, 46, CURSOR)?;
                d.fill(stage, x + TAB, y + LINE_Y + 50, progress, 2, CURSOR)?;
                (
                    stage,
                    x,
                    y,
                    if matches!(last, Paint::Typing(..)) {
                        TYPING_HEIGHT
                    } else {
                        h
                    },
                )
            }
            Paint::Drag(dx, dy) => {
                if let Paint::Drag(px, py) = last {
                    d.copy(
                        background,
                        stage,
                        x + px,
                        y + py,
                        a.popup.w,
                        a.popup.h,
                        x + px,
                        y + py,
                    )?;
                } else {
                    d.copy(background, stage, x, y, w, h, x, y)?;
                }
                d.copy(popup, stage, 0, 0, a.popup.w, a.popup.h, x + dx, y + dy)?;
                (stage, x, y, h)
            }
            Paint::Scroll(top) => (content, 0, top, h),
        };
        // Publish the pixels and a checked source ID with ONE XCopyArea.
        // The first three pixels in the document gutter are reserved for it.
        let id = if scene.mode == Mode::Idle { 0 } else { n };
        for (i, color) in stamp(id).into_iter().enumerate() {
            d.fill(from, sx + i, sy, 1, 1, color)?;
        }
        d.copy(from, d.root, sx, sy, w, rows, x, y)?;
        if matches!(paint, Paint::Scroll(_)) {
            d.fill(content, 0, sy, 3, 1, 0xf6f8fb)?;
        }
        // A later edit must not inherit the last popup.
        if matches!(paint, Paint::Scroll(_)) && matches!(last, Paint::Drag(..)) {
            d.copy(background, stage, x, y, w, h, x, y)?;
        }
        d.sync()?;
        paints += 1;
        if paints == 1 {
            println!("READY");
            io::stdout().flush()?;
        }
        if scene.mode == Mode::Idle {
            loop {
                thread::park();
            }
        }
        last = paint;
        n += 1;
    }
}
