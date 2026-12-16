//! Cost of one editor frame while a pen stroke is being drawn, split by
//! phase. Synthetic pixels only: no window, capture or clipboard. The
//! "present" column times the in-place RGBA to BGRA swizzle plus one copy of
//! the frame, which stands in for the Direct2D bitmap upload.
//!
//! Run with `cargo run --release --example editor_stroke_bench`.
use snipping_tool_ul::{
    capture::CapturedScreen,
    config::Config,
    editor_ui::EditorUi,
    geometry::{Color, Point, Size},
    preview::EditorView,
    preview_render::PreviewRenderer,
    state::OverlayState,
    tools::{Annotation, AnnotationTool, ToolKind},
};
use std::{hint::black_box, time::Instant};

fn screen(width: u32, height: u32) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let ink = ((x * 7 + y * 13) % 29 == 0) as u8 * 180;
            [240 - ink, 238 - ink, (y / 9 % 256) as u8, 255]
        })
        .collect()
}

fn editor(width: u32, height: u32) -> OverlayState {
    let mut s = OverlayState::new(
        CapturedScreen {
            pixels: screen(width, height),
            width,
            height,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    );
    s.preview_mode = true;
    let (cw, ch) = (width as f32 / 4., height as f32 / 3.);
    for i in 0..12 {
        let p = Point::new((i % 4) as f32 * cw + 20., (i / 4) as f32 * ch + 20.);
        s.annotations.push(if i % 6 == 5 {
            Annotation::Pixelate {
                top_left: p,
                size: Size::new(cw * 0.6, ch * 0.5),
                block_size: 8,
            }
        } else {
            Annotation::Arrow {
                start: p,
                end: Point::new(p.x + cw * 0.6, p.y + ch * 0.5),
                color: Color::red(),
                thickness: 5.,
            }
        });
    }
    s.active_tool = ToolKind::Pencil;
    s
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let ui = EditorUi::new(&Config::default());
    let view = EditorView::default();
    for (w, h) in [(1920u32, 1080u32), (2560, 1440), (3840, 2160)] {
        let mut s = editor(w, h);
        let mut renderer = PreviewRenderer::default();
        let mut frame = tiny_skia::Pixmap::new(w, h).unwrap();
        let mut upload = vec![0u8; frame.data().len()];
        // Warm caches: chrome layer, resampled image and committed marks.
        ui.draw_base(&mut frame, 1.);
        renderer.draw(&s, &mut frame, &view, 1.);
        ui.draw_controls(&mut frame, 1., &mut s, 1.);
        s.pencil_tool
            .on_mouse_down(Point::new(w as f32 * 0.3, h as f32 * 0.5));
        let (mut base, mut draw, mut controls, mut present) = (vec![], vec![], vec![], vec![]);
        for step in 1..=120 {
            let t = step as f32;
            s.pencil_tool.on_mouse_move(Point::new(
                w as f32 * 0.3 + t * 3.,
                h as f32 * 0.5 + (t * 0.2).sin() * 40.,
            ));
            let a = Instant::now();
            ui.draw_base(&mut frame, 1.);
            let b = Instant::now();
            renderer.draw(&s, &mut frame, &view, 1.);
            let c = Instant::now();
            ui.draw_controls(&mut frame, 1., &mut s, 1.);
            let d = Instant::now();
            for px in frame.data_mut().chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            upload.copy_from_slice(frame.data());
            black_box(&upload);
            let e = Instant::now();
            let ms = |x: Instant, y: Instant| (y - x).as_secs_f64() * 1e3;
            base.push(ms(a, b));
            draw.push(ms(b, c));
            controls.push(ms(c, d));
            present.push(ms(d, e));
        }
        let (b, d, c, p) = (
            median(base),
            median(draw),
            median(controls),
            median(present),
        );
        println!(
            "{w}x{h} full stroke frame: base {b:.2} ms, image+marks {d:.2} ms, controls {c:.2} ms, present {p:.2} ms, total {:.2} ms",
            b + d + c + p
        );

        // The same stroke, but every move after the first repaints and
        // uploads only the area the mark covers.
        let _ = s.pencil_tool.on_mouse_up(Point::new(0., 0.));
        s.pencil_tool
            .on_mouse_down(Point::new(w as f32 * 0.3, h as f32 * 0.5));
        s.pencil_tool
            .on_mouse_move(Point::new(w as f32 * 0.3 + 1., h as f32 * 0.5));
        ui.draw_base(&mut frame, 1.);
        renderer.draw(&s, &mut frame, &view, 1.);
        ui.draw_controls(&mut frame, 1., &mut s, 1.);
        let (mut partial, mut areas) = (vec![], vec![]);
        for step in 1..=120 {
            let t = step as f32;
            s.pencil_tool.on_mouse_move(Point::new(
                w as f32 * 0.3 + t * 3.,
                h as f32 * 0.5 + (t * 0.2).sin() * 40.,
            ));
            let a = Instant::now();
            let r = renderer
                .draw_stroke(&s, &mut frame, &view, 1.)
                .expect("partial frame");
            let stride = w as usize * 4;
            for y in r[1] as usize..r[3] as usize {
                let row = &mut frame.data_mut()
                    [y * stride + r[0] as usize * 4..y * stride + r[2] as usize * 4];
                for px in row.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let (s0, s1) = (
                    y * stride + r[0] as usize * 4,
                    y * stride + r[2] as usize * 4,
                );
                upload[s0..s1].copy_from_slice(&frame.data()[s0..s1]);
            }
            black_box(&upload);
            partial.push((Instant::now() - a).as_secs_f64() * 1e3);
            areas.push((r[2] - r[0]) as f64 * (r[3] - r[1]) as f64 / (w * h) as f64);
        }
        let area = median(areas) * 100.;
        let pt = median(partial);
        println!(
            "{w}x{h} partial stroke frame: {pt:.2} ms total ({area:.1}% of the frame repainted), {:.1}x faster",
            (b + d + c + p) / pt
        );
    }
}
