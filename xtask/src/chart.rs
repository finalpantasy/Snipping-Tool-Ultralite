use crate::{write_crlf, Res};
use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;

// Values are medians from docs/PERFORMANCE.md, measured October 14, 2026 on one
// Windows 11 PC. Each row has its own scale; lower is better everywhere.
// None means not measured. Run: cargo xtask chart

const APPS: [&str; 5] = [
    "Snipping Tool UL",
    "Windows Snipping Tool",
    "ShareX",
    "Greenshot",
    "Flameshot",
];

#[derive(Clone, Copy)]
enum V {
    I(i64),
    F(f64),
}
impl V {
    fn f(self) -> f64 {
        match self {
            V::I(i) => i as f64,
            V::F(f) => f,
        }
    }
}
use V::{F, I};

struct Row {
    label: &'static str,
    detail: &'static str,
    unit: &'static str,
    vals: [Option<V>; 5],
    word: &'static str,
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            label: "Start a snip",
            detail: "hotkey to selection screen",
            unit: "ms",
            vals: [Some(I(126)), Some(I(416)), Some(I(265)), Some(I(280)), None],
            word: "fastest",
        },
        Row {
            label: "Image on clipboard",
            detail: "after you let go of the mouse",
            unit: "ms",
            vals: [Some(I(51)), Some(I(114)), Some(I(158)), Some(I(63)), None],
            word: "fastest",
        },
        Row {
            label: "Memory while snipping",
            detail: "RAM in use during a capture",
            unit: "MB",
            vals: [Some(I(14)), Some(I(474)), Some(I(1254)), Some(I(133)), None],
            word: "least",
        },
        Row {
            label: "Memory in the background",
            detail: "waiting in the tray",
            unit: "MB",
            vals: [
                Some(F(2.0)),
                Some(I(0)),
                Some(I(106)),
                Some(I(45)),
                Some(F(8.1)),
            ],
            word: "least",
        },
        Row {
            label: "Space on disk",
            detail: "unpacked or installed size",
            unit: "MB",
            vals: [
                Some(F(9.6)),
                Some(I(420)),
                Some(I(517)),
                Some(F(9.0)),
                Some(I(95)),
            ],
            word: "smallest",
        },
    ]
}

fn note(i: usize, j: usize) -> Option<&'static str> {
    match (i, j) {
        (3, 1) => Some("0 MB, not running"),
        (2, 4) | (0, 4) | (1, 4) => Some("not measured"),
        _ => None,
    }
}

struct Theme {
    ul: &'static str,
    other: &'static str,
    text: &'static str,
    muted: &'static str,
    rule: &'static str,
}

const FONT: &str =
    "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'Noto Sans', Helvetica, Arial, sans-serif";
const WIDTH: i64 = 880;
const NAME_X: i64 = 232;
const BAR_X: i64 = 390;
const BAR_MAX: f64 = 280.0;
const TOP: i64 = 60;
const BAR_H: i64 = 12;
const GAP: i64 = 4;
const ROW_PAD: i64 = 30;
const ORDINALS: [&str; 5] = ["", "2nd ", "3rd ", "4th ", "5th "];

/// Python's `f"{n:,}"`.
fn commas(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// Python's round(): half to even.
fn round_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        (r - x.signum()) as i64
    } else {
        r as i64
    }
}

fn fmt(v: V, unit: &str) -> String {
    let text = match v {
        V::F(f) if f < 20.0 => {
            let s = format!("{f:.1}");
            let (int, frac) = s.split_once('.').unwrap();
            format!("{}.{frac}", commas(int.parse().unwrap()))
        }
        v => commas(round_even(v.f())),
    };
    format!("{text} {unit}")
}

fn bar(x: i64, y: f64, w: f64, color: &str) -> String {
    let w = w.max(3.0);
    if w < 8.0 {
        return format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{w:.1}\" height=\"{BAR_H}\" fill=\"{color}\"/>"
        );
    }
    let r = 4.0;
    format!(
        "<path d=\"M{x},{y} h{a:.1} a4,4 0 0 1 4,4 v{v} a4,4 0 0 1 -4,4 h-{a:.1} z\" fill=\"{color}\"/>",
        a = w - r,
        v = BAR_H - 8,
    )
}

fn row_height() -> i64 {
    APPS.len() as i64 * (BAR_H + GAP) - GAP + ROW_PAD
}

/// Python's repr of `int + 10.5`-style values (always has a fractional part here).
fn fl(x: f64) -> String {
    format!("{x:?}")
}

fn chart(t: &Theme) -> String {
    let rows = rows();
    let height = TOP + row_height() * rows.len() as i64 + 4;
    let desc: Vec<String> = rows
        .iter()
        .map(|r| {
            let parts: Vec<String> = APPS
                .iter()
                .zip(r.vals.iter())
                .map(|(a, v)| {
                    format!(
                        "{a} {}",
                        v.map(|v| fmt(v, r.unit))
                            .unwrap_or_else(|| "not measured".into())
                    )
                })
                .collect();
            format!("{}: {}", r.label, parts.join(", "))
        })
        .collect();
    let mut out: Vec<String> = vec![
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height}\" viewBox=\"0 0 {WIDTH} {height}\" font-family=\"{FONT}\" role=\"img\" aria-labelledby=\"t d\">"),
        "<title id=\"t\">Snipping Tool UL compared with Windows Snipping Tool, ShareX, Greenshot and Flameshot</title>".into(),
        format!("<desc id=\"d\">{}. Lower is better.</desc>", desc.join("; ")),
        format!("<rect x=\"{NAME_X}\" y=\"16\" width=\"12\" height=\"12\" rx=\"2\" fill=\"{}\"/>", t.ul),
        format!("<text x=\"{}\" y=\"26.5\" font-size=\"14\" font-weight=\"600\" fill=\"{}\">Snipping Tool UL</text>", NAME_X + 18, t.text),
        format!("<rect x=\"{}\" y=\"16\" width=\"12\" height=\"12\" rx=\"2\" fill=\"{}\"/>", NAME_X + 160, t.other),
        format!("<text x=\"{}\" y=\"26.5\" font-size=\"14\" fill=\"{}\">Other snipping tools</text>", NAME_X + 178, t.text),
        format!("<text x=\"{}\" y=\"26.5\" font-size=\"13\" fill=\"{}\" text-anchor=\"end\">Lower is better</text>", WIDTH - 8, t.muted),
    ];
    for (i, r) in rows.iter().enumerate() {
        let y = TOP + i as i64 * row_height();
        let top = r
            .vals
            .iter()
            .flatten()
            .map(|v| v.f())
            .fold(f64::MIN, f64::max);
        if i > 0 {
            out.push(format!("<line x1=\"0\" x2=\"{WIDTH}\" y1=\"{0}\" y2=\"{0}\" stroke=\"{1}\" stroke-width=\"1\"/>", y - 14, t.rule));
        }
        out.push(format!(
            "<text x=\"0\" y=\"{}\" font-size=\"15\" font-weight=\"600\" fill=\"{}\">{}</text>",
            y + 13,
            t.text,
            r.label
        ));
        out.push(format!(
            "<text x=\"0\" y=\"{}\" font-size=\"12.5\" fill=\"{}\">{}</text>",
            y + 32,
            t.muted,
            r.detail
        ));
        for (j, (app, v)) in APPS.iter().zip(r.vals.iter()).enumerate() {
            let by = y + j as i64 * (BAR_H + GAP);
            let ul = j == 0;
            let (ink, weight) = if ul {
                (t.text, "600")
            } else {
                (t.muted, "400")
            };
            let ty = fl(by as f64 + 10.5);
            out.push(format!(
                "<text x=\"{}\" y=\"{ty}\" font-size=\"12.5\" font-weight=\"{weight}\" fill=\"{ink}\" text-anchor=\"end\">{app}</text>",
                BAR_X - 10
            ));
            let nt = note(i, j);
            let zero_note = nt.is_some() && v.map(|v| v.f() == 0.0).unwrap_or(false);
            let Some(v) = *v else {
                out.push(format!("<text x=\"{BAR_X}\" y=\"{ty}\" font-size=\"12.5\" font-style=\"italic\" fill=\"{}\">{}</text>", t.muted, nt.unwrap_or("None")));
                continue;
            };
            if zero_note {
                out.push(format!("<text x=\"{BAR_X}\" y=\"{ty}\" font-size=\"12.5\" font-style=\"italic\" fill=\"{}\">{}</text>", t.muted, nt.unwrap()));
                continue;
            }
            let w = v.f() / top * BAR_MAX;
            out.push(bar(BAR_X, by as f64, w, if ul { t.ul } else { t.other }));
            let mut s = String::new();
            write!(s, "<text x=\"{:.1}\" y=\"{ty}\" font-size=\"12.5\" font-weight=\"{weight}\" fill=\"{ink}\">{}</text>", BAR_X as f64 + w.max(3.0) + 8.0, fmt(v, r.unit)).unwrap();
            out.push(s);
        }
        let mut measured: Vec<f64> = r.vals.iter().flatten().map(|v| v.f()).collect();
        measured.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let rank = measured
            .iter()
            .position(|m| *m == r.vals[0].unwrap().f())
            .unwrap();
        out.push(format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"15\" font-weight=\"700\" fill=\"{}\" text-anchor=\"end\">UL: {}{}</text>",
            WIDTH - 8,
            y + 22,
            t.text,
            ORDINALS[rank],
            r.word
        ));
    }
    out.push("</svg>".into());
    out.join("\n") + "\n"
}

pub fn run(root: &Path) -> Res<ExitCode> {
    let media = root.join("docs").join("media");
    let themes = [
        (
            "light",
            Theme {
                ul: "#00849E",
                other: "#9AA3AD",
                text: "#1F2328",
                muted: "#59636E",
                rule: "#D1D9E0",
            },
        ),
        (
            "dark",
            Theme {
                ul: "#24A3BA",
                other: "#6A727C",
                text: "#E6EDF3",
                muted: "#9198A1",
                rule: "#3D444D",
            },
        ),
    ];
    for (name, theme) in &themes {
        write_crlf(&media.join(format!("comparison-{name}.svg")), &chart(theme))?;
        println!("wrote comparison-{name}.svg");
    }
    Ok(ExitCode::SUCCESS)
}
