use snipping_tool_ul::{
    capture::CapturedScreen,
    config::Config,
    geometry::{Color, Point},
    state::OverlayState,
    tools::{resize_annotation, Annotation, ResizeHandle, ToolKind},
};

fn overlay() -> OverlayState {
    OverlayState::new(
        CapturedScreen {
            pixels: vec![255; 8 * 8 * 4],
            width: 8,
            height: 8,
            x_offset: 0,
            y_offset: 0,
            scale_factor: 1.,
        },
        &Config::default(),
    )
}

/// Enter a text re-edit the way the Select tool does.
fn start_reedit(o: &mut OverlayState, color: Color) {
    let old = Annotation::Text {
        position: Point::new(1., 2.),
        text: "Caption".into(),
        color,
        font_size: 20.,
    };
    o.text_edit_origin = Some((0, old));
    o.text_input_active = true;
    o.text_input_buffer = "Caption".into();
    o.text_input_position = Point::new(1., 2.);
    o.text_input_font_size = 20.;
    o.text_edit_prev_color = Some(o.current_color);
    o.current_color = color;
    o.active_tool = ToolKind::Select;
}

#[test]
fn text_reedit_commit_restores_the_drawing_color() {
    let mut o = overlay();
    let blue = Color::new(0., 0., 1., 1.);
    o.set_color_all(Color::red());
    start_reedit(&mut o, blue);
    assert_eq!(o.current_color, blue);
    o.commit_text();
    assert_eq!(o.current_color, Color::red());
    assert!(o.text_edit_prev_color.is_none());
}

#[test]
fn text_reedit_escape_restores_the_drawing_color() {
    let mut o = overlay();
    let blue = Color::new(0., 0., 1., 1.);
    o.set_color_all(Color::red());
    start_reedit(&mut o, blue);
    o.restore_text_edit_color();
    assert_eq!(o.current_color, Color::red());
}

#[test]
fn pencil_resize_follows_the_pointer_despite_thickness() {
    let mut a = Annotation::Pencil {
        points: vec![Point::new(0., 0.), Point::new(100., 100.)],
        color: Color::red(),
        thickness: 20.,
    };
    resize_annotation(&mut a, ResizeHandle::BottomRight, Point::new(110., 110.));
    let Annotation::Pencil { points, .. } = a else {
        unreachable!()
    };
    let near = |p: Point, x: f32, y: f32| (p.x - x).abs() < 0.01 && (p.y - y).abs() < 0.01;
    assert!(near(points[0], 0., 0.), "{:?}", points[0]);
    assert!(near(points[1], 110., 110.), "{:?}", points[1]);
}
