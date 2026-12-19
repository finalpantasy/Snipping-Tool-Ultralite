//! Operations UL offers to scripts and AI agents, shared by the command line
//! (`snipping-tool-ul capture | ocr | copy | monitors | windows | voice-note`)
//! and the MCP server (`snipping-tool-ul mcp`). Nothing here opens a window.

use crate::capture::ScreenRect;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// What to capture. Rectangles are physical desktop pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Every monitor, as one image of the virtual desktop.
    Screen,
    /// One monitor, numbered from 0 in `monitors()` order.
    Monitor(usize),
    Region(ScreenRect),
    /// The front-most window whose title contains this text (any case).
    Window(String),
    /// The window that has the keyboard focus.
    Foreground,
}

impl Target {
    /// Builds a target from the MCP `screenshot`/`ocr` arguments.
    pub fn from_args(args: &Value) -> Result<Self, String> {
        let kind = args.get("target").and_then(Value::as_str);
        let monitor = args.get("monitor").and_then(Value::as_u64);
        let region = args.get("region").and_then(Value::as_str);
        let window = args.get("window").and_then(Value::as_str);
        match kind {
            Some("monitor") => Ok(Self::Monitor(monitor.unwrap_or(0) as usize)),
            Some("region") => region
                .ok_or("region needs \"region\": \"x,y,width,height\"".to_string())?
                .parse()
                .map(Self::Region),
            Some("window") => window
                .filter(|w| !w.trim().is_empty())
                .map(|w| Self::Window(w.to_string()))
                .ok_or("window needs \"window\": part of its title".to_string()),
            Some("foreground") => Ok(Self::Foreground),
            Some("screen") => Ok(Self::Screen),
            Some(other) => Err(format!(
                "Unknown target {other:?}; use screen, monitor, region, window or foreground"
            )),
            // No kind: infer it from whichever detail was given.
            None => Ok(if let Some(r) = region {
                Self::Region(r.parse()?)
            } else if let Some(w) = window {
                Self::Window(w.to_string())
            } else if let Some(m) = monitor {
                Self::Monitor(m as usize)
            } else {
                Self::Screen
            }),
        }
    }
}

/// A captured image: straight RGBA8 and where it was on the desktop.
pub struct Shot {
    pub rect: ScreenRect,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub title: String,
    pub rect: ScreenRect,
    pub foreground: bool,
}

pub fn rect_json(r: ScreenRect) -> Value {
    json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height})
}

/// Physical monitor rectangles. Empty where the platform cannot list them.
pub fn monitors() -> Vec<ScreenRect> {
    #[cfg(windows)]
    {
        crate::capture::monitor_rects()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Visible top-level windows with a title, front to back. UL's own are left out.
pub fn windows() -> Vec<WindowInfo> {
    #[cfg(windows)]
    {
        win::windows()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// The front-most window whose title contains `query`, ignoring case.
pub fn find_window<'a>(windows: &'a [WindowInfo], query: &str) -> Option<&'a WindowInfo> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    windows
        .iter()
        .find(|w| w.title.to_lowercase() == query)
        .or_else(|| {
            windows
                .iter()
                .find(|w| w.title.to_lowercase().contains(&query))
        })
}

/// Captures what is on screen now. A window target captures the pixels shown
/// in that window's area, so anything covering it is captured too.
pub fn capture(target: &Target) -> Result<Shot, String> {
    #[cfg(windows)]
    {
        use crate::capture::{capture_region, virtual_bounds};
        let rect = match target {
            Target::Screen => virtual_bounds(),
            Target::Monitor(i) => {
                let all = monitors();
                *all.get(*i).ok_or_else(|| {
                    format!("No monitor {i}; there are {} (numbered from 0)", all.len())
                })?
            }
            Target::Region(r) => *r,
            Target::Window(query) => {
                let all = windows();
                find_window(&all, query)
                    .ok_or_else(|| format!("No visible window title contains {query:?}"))?
                    .rect
            }
            Target::Foreground => {
                windows()
                    .into_iter()
                    .find(|w| w.foreground)
                    .ok_or("No foreground window")?
                    .rect
            }
        };
        let rect = rect
            .intersect(virtual_bounds())
            .ok_or("That area is off screen")?;
        let screen = capture_region(rect).map_err(|e| e.to_string())?;
        Ok(Shot {
            rect: screen.bounds(),
            rgba: screen.pixels,
        })
    }
    #[cfg(not(windows))]
    {
        if *target != Target::Screen {
            return Err("Only full-screen capture is available on this system".into());
        }
        let screen = crate::capture::create_capturer()
            .and_then(|c| c.capture_all_screens())
            .map_err(|e| e.to_string())?
            .into_iter()
            .next()
            .ok_or("No screens captured")?;
        Ok(Shot {
            rect: screen.bounds(),
            rgba: screen.pixels,
        })
    }
}

/// A fresh `shot-<time>.png` path in the temp folder, for captures an agent
/// asked for without naming a file.
pub fn temp_shot_path() -> PathBuf {
    let dir = std::env::temp_dir().join("snipping-tool-ul");
    let name = chrono::Local::now()
        .format("shot-%Y-%m-%d_%H%M%S_%3f.png")
        .to_string();
    crate::export::free_name(&dir.join(name))
}

/// Saves as PNG, JPEG or WebP by extension, creating the folder.
pub fn save(shot: &Shot, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    crate::export::save_image_to_path(shot.rgba.clone(), shot.rect.width, shot.rect.height, path)
}

pub fn copy_image(rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    crate::export::copy_to_clipboard(rgba, width, height)
}

/// Reads an image file as RGBA8.
pub fn load_image(path: &Path) -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Ok((img.into_raw(), w, h))
}

/// A PNG no larger than `max_side` on its long edge, for returning to a model.
pub fn preview_png(rgba: &[u8], width: u32, height: u32, max_side: u32) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or("Invalid image")?;
    let long = width.max(height);
    let img = if max_side > 0 && long > max_side {
        let scale = max_side as f64 / long as f64;
        let w = ((width as f64 * scale).round() as u32).max(1);
        let h = ((height as f64 * scale).round() as u32).max(1);
        image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Vec::new();
    let (w, h) = img.dimensions();
    crate::png_encode::write_rgba_fast(&mut out, img.as_raw(), w, h)?;
    Ok(out)
}

pub fn ocr(rgba: Vec<u8>, width: u32, height: u32) -> Result<String, String> {
    crate::ocr::extract_text_owned(rgba, width, height)
}

pub fn ocr_words(rgba: Vec<u8>, width: u32, height: u32) -> Result<Value, String> {
    let words = crate::ocr::find_words_owned(rgba, width, height)?;
    Ok(Value::Array(
        words
            .into_iter()
            .map(|w| json!({"text": w.text, "line": w.line, "x": w.x, "y": w.y, "width": w.w, "height": w.h}))
            .collect(),
    ))
}

const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];

pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Puts a file on the clipboard: images as pictures (paste into chats and
/// documents), anything else as the file itself (paste into Explorer, chats).
/// Returns "image" or "file".
pub fn copy_file(path: &Path) -> Result<&'static str, String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if is_image_path(&path) {
        if let Ok((rgba, w, h)) = load_image(&path) {
            copy_image(&rgba, w, h)?;
            return Ok("image");
        }
    }
    #[cfg(windows)]
    {
        // canonicalize returns a \\?\ path; Explorer and chats want the plain one.
        let plain = PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"));
        let ticket = crate::clipboard_queue::reserve();
        let written = crate::clipboard_queue::run(ticket, || {
            crate::clipboard_image::write_files(&[plain.as_path()]).map(|_| ())
        })?;
        if !written {
            return Err("A newer clipboard request replaced this one".into());
        }
        Ok("file")
    }
    #[cfg(not(windows))]
    {
        Err("Only images can be copied on this system".into())
    }
}

/// Records a voice note for `seconds`, saves it in the recordings folder (or
/// `out`) and puts the file on the clipboard.
#[cfg(windows)]
pub fn voice_note(
    seconds: f64,
    microphone: bool,
    pc_sound: bool,
    out: Option<&Path>,
) -> Result<crate::recording::voice::Note, String> {
    use crate::recording::voice::{Sources, VoiceRecorder};
    if !(0.5..=600.0).contains(&seconds) {
        return Err("Record between 0.5 and 600 seconds".into());
    }
    let path = match out {
        Some(p) => p.to_path_buf(),
        None => {
            let dir = crate::recording::recordings_dir()?;
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            crate::recording::new_voice_note_path(&dir)
        }
    };
    let recorder = VoiceRecorder::start(
        Sources {
            microphone,
            pc_sound,
        },
        path,
    )?;
    std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    let note = recorder.stop()?;
    copy_file(&note.path)?;
    Ok(note)
}

#[cfg(windows)]
mod win {
    use super::WindowInfo;
    use crate::capture::ScreenRect;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    struct Walk {
        foreground: HWND,
        out: Vec<WindowInfo>,
    }

    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls back synchronously with the `Walk` pointer
        // passed below, which outlives the call.
        let walk = &mut *(data.0 as *mut Walk);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return true.into();
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok()
            && cloaked != 0
        {
            return true.into();
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return true.into();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        let title = String::from_utf16_lossy(&buf[..n]);
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            return true.into();
        }
        if r.right - r.left > 1 && r.bottom - r.top > 1 && !title.trim().is_empty() {
            walk.out.push(WindowInfo {
                title,
                rect: ScreenRect::between((r.left, r.top), (r.right, r.bottom)),
                foreground: hwnd == walk.foreground,
            });
        }
        true.into()
    }

    pub fn windows() -> Vec<WindowInfo> {
        let mut walk = Walk {
            foreground: unsafe { GetForegroundWindow() },
            out: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut walk as *mut Walk as isize));
        }
        walk.out
    }
}
