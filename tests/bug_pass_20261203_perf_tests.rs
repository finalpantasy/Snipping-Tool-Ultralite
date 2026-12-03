use snipping_tool_ul::{
    capture::CapturedScreen,
    config::Config,
    export,
    geometry::{Color, Point, Size},
    overlay::selection::Selection,
    state::OverlayState,
    tools::Annotation,
};

fn annotated(preview_mode: bool) -> OverlayState {
    let (width, height) = (64u32, 48u32);
    let mut pixels = vec![255u8; (width * height * 4) as usize];
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        p[0] = (i * 7) as u8;
        p[1] = (i / 64 * 5) as u8;
    }
    let mut o = OverlayState::new(
        CapturedScreen {
            pixels,
            width,
            height,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    );
    o.preview_mode = preview_mode;
    o.canvas_height = height;
    o.selection = Some(Selection {
        x: 4.,
        y: 3.,
        width: 50.,
        height: 40.,
    });
    o.annotations.push(Annotation::Arrow {
        start: Point::new(6., 6.),
        end: Point::new(40., 30.),
        color: Color::red(),
        thickness: 4.,
    });
    o.annotations.push(Annotation::Pixelate {
        top_left: Point::new(20., 10.),
        size: Size::new(20., 16.),
        block_size: 4,
    });
    o
}

/// Copy now draws the annotations on its worker. What it copies must be
/// exactly what the UI thread used to flatten.
#[test]
fn copy_flattened_on_the_worker_matches_the_ui_thread_flatten() {
    for preview_mode in [true, false] {
        let o = annotated(preview_mode);
        let expected = o.flattened_selection().unwrap();
        let (pixels, w, h, to_flatten) = o.selection_to_flatten().unwrap();
        assert_eq!(to_flatten.is_empty(), !preview_mode);
        let copied = if to_flatten.is_empty() {
            pixels
        } else {
            export::flatten_annotations(&pixels, w, h, &to_flatten)
        };
        assert_eq!((copied, w, h), expected, "preview_mode {preview_mode}");
    }
}

#[test]
fn copy_without_annotations_hands_over_the_crop_unchanged() {
    let mut o = annotated(true);
    o.annotations.clear();
    let (pixels, w, h, to_flatten) = o.selection_to_flatten().unwrap();
    assert!(to_flatten.is_empty());
    assert_eq!((pixels, w, h), o.flattened_selection().unwrap());
}

#[test]
fn copy_without_a_selection_prepares_nothing() {
    let mut o = annotated(true);
    o.selection = None;
    assert!(o.selection_to_flatten().is_none());
}
