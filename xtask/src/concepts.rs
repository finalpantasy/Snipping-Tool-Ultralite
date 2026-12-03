//! Headless visual studies (frosted-glass concepts). No app windows, screenshots or product changes.
use crate::{write_crlf, Res};
use std::fmt;
use std::ops::{Add, Div, Mul, Sub};
use std::path::Path;
use std::process::ExitCode;

/// A number that prints the way Python prints it: ints plain, floats with a fractional part ("530.0").
#[derive(Clone, Copy)]
enum Num {
    I(i64),
    F(f64),
}
impl From<i32> for Num {
    fn from(v: i32) -> Num {
        Num::I(v as i64)
    }
}
impl From<usize> for Num {
    fn from(v: usize) -> Num {
        Num::I(v as i64)
    }
}
impl From<f64> for Num {
    fn from(v: f64) -> Num {
        Num::F(v)
    }
}
impl Num {
    fn f(self) -> f64 {
        match self {
            Num::I(i) => i as f64,
            Num::F(f) => f,
        }
    }
}
impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Num::I(i) => write!(f, "{i}"),
            Num::F(x) => write!(f, "{x:?}"),
        }
    }
}
macro_rules! op {
    ($tr:ident, $m:ident, $int:expr, $flt:expr) => {
        impl<T: Into<Num>> $tr<T> for Num {
            type Output = Num;
            fn $m(self, rhs: T) -> Num {
                match (self, rhs.into()) {
                    (Num::I(a), Num::I(b)) => $int(a, b),
                    (a, b) => Num::F($flt(a.f(), b.f())),
                }
            }
        }
    };
}
op!(Add, add, |a, b| Num::I(a + b), |a, b| a + b);
op!(Sub, sub, |a, b| Num::I(a - b), |a, b| a - b);
op!(Mul, mul, |a, b| Num::I(a * b), |a, b| a * b);
op!(
    Div,
    div,
    |a: i64, b: i64| Num::F(a as f64 / b as f64),
    |a, b| a / b
);

/// Python's html.escape(s) with quote=True.
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn text(
    x: impl Into<Num>,
    y: impl Into<Num>,
    s: &str,
    size: impl Into<Num>,
    color: &str,
    weight: impl Into<Num>,
    anchor: &str,
) -> String {
    format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"Segoe UI\" font-size=\"{}\" font-weight=\"{}\" fill=\"{color}\" text-anchor=\"{anchor}\" opacity=\"1\">{}</text>",
        x.into(),
        y.into(),
        size.into(),
        weight.into(),
        escape(s)
    )
}
#[allow(clippy::too_many_arguments)]
fn rect(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    h: impl Into<Num>,
    r: impl Into<Num>,
    fill: &str,
    opacity: impl Into<Num>,
    stroke: &str,
) -> String {
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{fill}\" fill-opacity=\"{}\" stroke=\"{stroke}\" stroke-width=\"1\"/>",
        x.into(),
        y.into(),
        w.into(),
        h.into(),
        r.into(),
        opacity.into()
    )
}
fn icon_path(name: &str) -> &'static str {
    match name {
        "crop" => r##"<path d="M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6"/>"##,
        "plus" => r##"<path d="M12 5v14M5 12h14"/>"##,
        "down" => r##"<path d="m8 10 4 4 4-4"/>"##,
        "clock" => r##"<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3 2"/>"##,
        "window" => r##"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18"/>"##,
        "copy" => {
            r##"<rect x="8" y="8" width="12" height="13" rx="2"/><path d="M15 8V3H4v13h4"/>"##
        }
        "save" => r##"<path d="M5 3h12l4 4v14H3V3h2Z"/><path d="M7 3v6h10V3M7 21v-7h10v7"/>"##,
        "upload" => r##"<path d="M12 16V3m-5 5 5-5 5 5M4 15v6h16v-6"/>"##,
        "settings" => {
            r##"<circle cx="12" cy="12" r="3"/><path d="m9 3-.6 2.5-2.2 1.3L3.7 6l-1.5 2.6L4 10.5v3L2.2 15.4l1.5 2.6 2.5-.8 2.2 1.3L9 21h6l.6-2.5 2.2-1.3 2.5.8 1.5-2.6L20 13.5v-3l1.8-1.9L20.3 6l-2.5.8-2.2-1.3L15 3Z"/>"##
        }
        "dots" => {
            r##"<circle cx="5" cy="12" r=".6"/><circle cx="12" cy="12" r=".6"/><circle cx="19" cy="12" r=".6"/>"##
        }
        "check" => r##"<path d="m5 12 4 4L19 6"/>"##,
        "pen" => r##"<path d="m5 16-1 5 5-1L21 8l-5-5L5 16Z M13 6l5 5"/>"##,
        "marker" => r##"<path d="m4 17 4 4 5-5-4-4-5 5Z M9 12l8-9 5 5-9 8M3 22h8"/>"##,
        "text" => r##"<path d="M4 4h16M12 4v17M8 21h8M4 4v3M20 4v3"/>"##,
        "shape" => {
            r##"<rect x="3" y="3" width="12" height="12" rx="2"/><circle cx="16" cy="16" r="5"/>"##
        }
        "blur" => {
            r##"<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M9 3v18M15 3v18M3 9h18M3 15h18"/>"##
        }
        "arrow" => r##"<path d="M4 20 20 4M10 4h10v10"/>"##,
        "undo" => r##"<path d="M8 4 3 9l5 5M3 9h10a7 7 0 1 1 0 14"/>"##,
        "redo" => r##"<path d="m16 4 5 5-5 5M21 9H11a7 7 0 1 0 0 14"/>"##,
        "min" => r##"<path d="M5 12h14"/>"##,
        "max" => r##"<rect x="6" y="6" width="12" height="12"/>"##,
        "close" => r##"<path d="m6 6 12 12M18 6 6 18"/>"##,
        _ => panic!("unknown icon {name}"),
    }
}
fn icon(
    name: &str,
    x: impl Into<Num>,
    y: impl Into<Num>,
    size: impl Into<Num>,
    color: &str,
    sw: impl Into<Num>,
) -> String {
    let size = size.into();
    format!(
        "<g transform=\"translate({},{}) scale({})\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" opacity=\"1\">{}</g>",
        x.into(),
        y.into(),
        size / 24,
        sw.into(),
        icon_path(name)
    )
}
fn rule(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    opacity: impl Into<Num>,
) -> String {
    format!(
        "<path d=\"M{} {}h{}\" stroke=\"white\" stroke-opacity=\"{}\"/>",
        x.into(),
        y.into(),
        w.into(),
        opacity.into()
    )
}
fn button(
    x: impl Into<Num>,
    y: impl Into<Num>,
    w: impl Into<Num>,
    label: &str,
    name: Option<&str>,
    primary: bool,
    disabled: bool,
) -> String {
    let (x, y, w) = (x.into(), y.into(), w.into());
    let fill = if primary { "#0b82f4" } else { "#ffffff" };
    let bg: Num = if primary { 1.into() } else { 0.065.into() };
    let color = if !disabled { "#ffffff" } else { "#96939f" };
    let mut s = rect(x, y, w, 32, 7, fill, bg, "none");
    match name {
        Some(n) => {
            s += &icon(n, x + 11, y + 8, 16, color, 1.65);
            s += &text(x + 34, y + 21, label, 13, color, 500, "start");
        }
        None => s += &text(x + w / 2, y + 21, label, 13, color, 500, "middle"),
    }
    s
}

const WALL: &str = r##"<g id="wallpaper">
 <rect width="1200" height="850" fill="#111218"/>
 <path d="M-100 580C90 730 265 654 433 530S699 409 954 590L1320 890V1080H-100Z" fill="#22283a"/>
 <path d="M-180 430C91 648 157 611 347 455S659 271 859 413L1350 770V840L887 514C679 367 580 384 404 532S99 755-180 570Z" fill="url(#ribbon)"/>
 <path d="M-130 394C100 589 148 541 322 392S604 223 850 380L1320 690" fill="none" stroke="#565571" stroke-opacity=".2" stroke-width="8"/>
 <path d="M1200-180C945 65 1049 209 794 263S408 141 192-50" fill="none" stroke="#353544" stroke-opacity=".18" stroke-width="180"/>
 </g>"##;

fn begin(w: i32, h: i32, x: Num, y: Num, pw: Num, ph: Num, tint: f64) -> String {
    let mut s = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n");
    s += r##"    <defs>
    <linearGradient id="ribbon" x1="0" y1="1" x2="1" y2="0"><stop stop-color="#252d48"/><stop offset=".46" stop-color="#645347"/><stop offset=".8" stop-color="#36313e"/></linearGradient>
    <linearGradient id="edge" x1="0" y1="0" x2="0" y2="1"><stop stop-color="white" stop-opacity=".16"/><stop offset=".3" stop-color="white" stop-opacity=".03"/><stop offset="1" stop-color="white" stop-opacity=".06"/></linearGradient>
    <filter id="glass" x="-20%" y="-25%" width="140%" height="150%"><feGaussianBlur stdDeviation="30"/></filter>
"##;
    s += "    <filter id=\"shadow\" x=\"-30%\" y=\"-40%\" width=\"160%\" height=\"190%\"><feGaussianBlur stdDeviation=\"24\"/></filter>\n";
    s += &format!("    <clipPath id=\"shell\"><rect x=\"{x}\" y=\"{y}\" width=\"{pw}\" height=\"{ph}\" rx=\"14\"/></clipPath>\n");
    s += "    </defs>";
    s += WALL;
    s += "<use href=\"#wallpaper\"/>\n";
    s += &format!(
        "    <rect x=\"{x}\" y=\"{}\" width=\"{pw}\" height=\"{ph}\" rx=\"14\" fill=\"black\" fill-opacity=\".55\" filter=\"url(#shadow)\"/>\n",
        y + 20
    );
    s += &format!(
        "    <g clip-path=\"url(#shell)\"><use href=\"#wallpaper\" filter=\"url(#glass)\"/>{}{}</g>\n",
        rect(x, y, pw, ph, 14, "#242329", tint, "none"),
        rect(x, y, pw, 42, 0, "#ffffff", 0.018, "none")
    );
    s += &format!(
        "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"13.5\" fill=\"none\" stroke=\"url(#edge)\"/>\n    ",
        x + 0.5,
        y + 0.5,
        pw - 1,
        ph - 1
    );
    s
}
fn chrome(x: Num, y: Num, w: Num) -> String {
    icon("crop", x + 18, y + 14, 16, "#f0f0f2", 1.7)
        + &text(
            x + 44,
            y + 26,
            "Snipping Tool UL",
            13,
            "#ecebf0",
            500,
            "start",
        )
        + &icon("min", x + w - 115, y + 13, 16, "#c7c4ce", 1.3)
        + &icon("max", x + w - 78, y + 13, 16, "#c7c4ce", 1.3)
        + &icon("close", x + w - 41, y + 13, 16, "#c7c4ce", 1.4)
}
fn cap(key: &str, x: Num, y: Num, w: Num) -> String {
    rect(x, y, w, 24, 5, "white", 0.04, "#ffffff12")
        + &text(x + w / 2, y + 16, key, 11, "#c4c0ce", 400, "middle")
}

fn n(v: i32) -> Num {
    Num::I(v as i64)
}

fn capture() -> String {
    let (x, y, w, h) = (n(200), n(116), n(660), n(414));
    let mut s = begin(1060, 680, x, y, w, h, 0.73) + &chrome(x, y, w) + &rule(x, y + 42, w, 0.055);
    s += &button(x + 18, y + 57, 84, "New", Some("plus"), true, false);
    s += &(button(
        x + 114,
        y + 57,
        128,
        "Rectangle",
        Some("crop"),
        false,
        false,
    ) + &icon("down", x + 224, y + 66, 14, "#b6b3bf", 1.65));
    s += &(button(x + 250, y + 57, 95, "None", Some("clock"), false, false)
        + &icon("down", x + 328, y + 66, 14, "#b6b3bf", 1.65));
    s += &(button(
        x + w - 153,
        y + 57,
        96,
        "Upload",
        Some("upload"),
        false,
        true,
    ) + &icon("settings", x + w - 39, y + 64, 18, "#c3c0ca", 1.65));
    s += &icon("crop", x + w / 2 - 16, y + 174, 32, "#a7a1b1", 1.25);
    s += &text(
        x + w / 2,
        y + 237,
        "Select an area to capture",
        15,
        "#e2dfe7",
        400,
        "middle",
    );
    s += &(cap("Ctrl", x + w / 2 - 65, y + 255, n(39))
        + &cap("Shift", x + w / 2 - 21, y + 255, n(45))
        + &cap("S", x + w / 2 + 29, y + 255, n(25)));
    s += &rule(x + 18, y + h - 43, w - 36, 0.06);
    s += &(icon("copy", x + 21, y + h - 28, 14, "#a8a3b3", 1.5)
        + &text(
            x + 44,
            y + h - 16,
            "Copies immediately",
            11,
            "#bcb7c7",
            400,
            "start",
        ));
    s += &text(
        x + w - 22,
        y + h - 16,
        "Preview opens automatically",
        11,
        "#bcb7c7",
        400,
        "end",
    );
    s += &(text(200, 576, "Capture window", 13, "#dedbe4", 500, "start")
        + &text(
            200,
            599,
            "Graphite glass \u{b7} quiet controls \u{b7} familiar Windows behavior",
            12,
            "#9d97aa",
            400,
            "start",
        ));
    s += &text(
        200,
        645,
        "DESIGN STUDY  /  glass simulated for review",
        10,
        "#868093",
        400,
        "start",
    );
    s + "</svg>"
}

fn document(x: Num, y: Num) -> String {
    let mut s = rect(x, y, 644, 354, 0, "#eeeae3", 1, "none");
    s += &text(x + 38, y + 42, "Weekend route", 25, "#25262a", 600, "start");
    s += &text(
        x + 38,
        y + 69,
        "A few things to check before heading out.",
        14,
        "#73716f",
        400,
        "start",
    );
    s += &format!(
        "<path d=\"M{} {}h568\" stroke=\"#d7d2cb\"/>",
        x + 38,
        y + 92
    );
    let rows = [
        ("09:00", "Coffee & a slow start"),
        ("10:30", "Take the riverside trail"),
        ("12:00", "Lunch near the old bridge"),
        ("14:00", "Leave time for the lookout"),
    ];
    for (i, (time, label)) in rows.iter().enumerate() {
        let cy = y + 127 + n(i as i32) * 43;
        s += &(text(x + 40, cy, time, 14, "#8a857d", 500, "start")
            + &text(x + 120, cy, label, 17, "#37383b", 400, "start"));
    }
    s += &rect(x + 119, y + 151, 233, 23, 2, "#efd778", 0.46, "none");
    s += &text(
        x + 120,
        y + 170,
        "Take the riverside trail",
        17,
        "#37383b",
        400,
        "start",
    );
    s += &format!(
        "<path d=\"M{} {}C{} {} {} {} {} {}m12-20-12 20 23 2\" fill=\"none\" stroke=\"#df6258\" stroke-width=\"3.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
        x + 452,
        y + 178,
        x + 420,
        y + 145,
        x + 392,
        y + 141,
        x + 369,
        y + 157
    );
    s += &text(
        x + 38,
        y + 323,
        "Trail map + water bottle",
        13,
        "#85807a",
        400,
        "start",
    );
    s
}

fn editor() -> String {
    let (x, y, w, h) = (n(120), n(62), n(940), n(654));
    let mut s = begin(1180, 808, x, y, w, h, 0.63) + &chrome(x, y, w) + &rule(x, y + 42, w, 0.055);
    s += &button(x + 18, y + 57, 82, "New", Some("plus"), true, false);
    s += &(button(
        x + 112,
        y + 57,
        128,
        "Rectangle",
        Some("crop"),
        false,
        false,
    ) + &icon("down", x + 222, y + 66, 14, "#b6b3bf", 1.65));
    s += &(button(x + 248, y + 57, 95, "None", Some("clock"), false, false)
        + &icon("down", x + 326, y + 66, 14, "#b6b3bf", 1.65));
    s += &(button(x + w - 309, y + 57, 82, "Copy", Some("copy"), false, false)
        + &button(x + w - 219, y + 57, 80, "Save", Some("save"), false, false)
        + &button(
            x + w - 131,
            y + 57,
            96,
            "Upload",
            Some("upload"),
            false,
            false,
        ));
    s += &icon("dots", x + w - 26, y + 64, 18, "#d7d3dd", 1.65);
    s += &rect(x + 18, y + 108, w - 36, 444, 8, "#0c0d10", 0.37, "none");
    s += &document(x + (w - 644) / 2, y + 152);
    // Annotation strip uses the same glass grammar, with functions grouped by task.
    let (tx, ty, tw) = (x + (w - 612) / 2, y + 568, n(612));
    s += &rect(tx, ty, tw, 46, 10, "#e6dfef", 0.085, "none");
    s += &(icon("undo", tx + 15, ty + 14, 17, "#c9c4d1", 1.65)
        + &icon("redo", tx + 52, ty + 14, 17, "#8f8999", 1.65));
    s += &format!(
        "<path d=\"M{} {}v22\" stroke=\"white\" stroke-opacity=\".09\"/>",
        tx + 89,
        ty + 12
    );
    s += &rect(tx + 103, ty + 7, 34, 32, 7, "#3b87ec", 0.26, "none");
    for (i, name) in ["pen", "marker", "text", "arrow", "shape", "blur", "crop"]
        .iter()
        .enumerate()
    {
        s += &icon(
            name,
            tx + 111 + n(i as i32) * 45,
            ty + 14,
            18,
            if i == 0 { "#d6e7ff" } else { "#d5cfde" },
            1.65,
        );
    }
    s += &format!(
        "<path d=\"M{} {}v22\" stroke=\"white\" stroke-opacity=\".09\"/>",
        tx + 430,
        ty + 12
    );
    s += &(rect(tx + 450, ty + 15, 16, 16, 8, "#ee776b", 1, "none")
        + &icon("down", tx + 472, ty + 15, 15, "#bdb6c9", 1.65)
        + &icon("dots", tx + 514, ty + 14, 18, "#d5cfde", 1.65));
    s += &text(tx + tw - 15, ty + 29, "100%", 11, "#c9c3d2", 400, "end");
    s += &(icon("check", x + 22, y + h - 23, 12, "#9ac8ac", 2)
        + &text(
            x + 42,
            y + h - 12,
            "Copied to clipboard",
            11,
            "#bdb6ca",
            400,
            "start",
        ));
    s += &text(
        x + w - 22,
        y + h - 12,
        "644 \u{d7} 354",
        11,
        "#aaa3b7",
        400,
        "end",
    );
    s += &(text(x, 753, "Annotation preview", 13, "#dedbe4", 500, "start")
        + &text(
            x,
            776,
            "The capture is the focus. Tools stay compact; Upload stays one click away.",
            12,
            "#9d97aa",
            400,
            "start",
        ));
    s += &text(
        x + w,
        776,
        "Illustrative capture \u{b7} simulated glass",
        10,
        "#868093",
        400,
        "end",
    );
    s + "</svg>"
}

pub fn run(root: &Path) -> Res<ExitCode> {
    let dir = root.join("design").join("frosted");
    for (name, svg) in [("capture-frosted", capture()), ("editor-frosted", editor())] {
        write_crlf(&dir.join(format!("{name}.svg")), &svg)?;
    }
    println!("Two concept SVGs generated. Production code unchanged.");
    Ok(ExitCode::SUCCESS)
}
