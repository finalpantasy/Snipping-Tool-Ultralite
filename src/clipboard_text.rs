//! One process-lifetime arboard clipboard: text everywhere, images off Windows.
//!
//! On Linux X11 the copying app has to keep answering paste requests. A
//! `Clipboard` dropped right after `set_image` takes the image with it unless
//! a clipboard manager happens to run, so a copied snip pasted as nothing.
//! Keeping one alive for the whole run fixes that and costs one X connection.
//!
//! Every system can also report the clipboard as busy while another app holds
//! it; writes retry for about a second before giving up.
use std::sync::Mutex;
use std::time::Duration;

static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

/// Waits before each retry of a write.
const WRITE_WAITS_MS: &[u64] = &[5, 10, 25, 50, 100, 200, 300, 400];
/// A paste runs on the interface thread, so it gives up sooner.
const READ_WAITS_MS: &[u64] = &[5, 20, 50];

fn with<T>(
    waits: &[u64],
    mut op: impl FnMut(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, String> {
    let mut guard = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    let mut waits = waits.iter();
    loop {
        let error = match guard.as_mut() {
            Some(clipboard) => match op(clipboard) {
                Ok(value) => return Ok(value),
                // Only a busy clipboard is worth another try.
                Err(arboard::Error::ClipboardOccupied) => {
                    "The clipboard is busy in another app".to_string()
                }
                Err(error) => {
                    // A broken connection (an X server restart) gets a new one.
                    if matches!(error, arboard::Error::Unknown { .. }) {
                        *guard = None;
                    }
                    return Err(error.to_string());
                }
            },
            None => match arboard::Clipboard::new() {
                Ok(clipboard) => {
                    *guard = Some(clipboard);
                    continue;
                }
                Err(error) => format!("Failed to open clipboard: {error}"),
            },
        };
        match waits.next() {
            Some(&ms) => std::thread::sleep(Duration::from_millis(ms)),
            None => return Err(error),
        }
    }
}

pub fn set_text(text: &str) -> Result<(), String> {
    with(WRITE_WAITS_MS, |clipboard| clipboard.set_text(text))
}

pub fn get_text() -> Option<String> {
    with(READ_WAITS_MS, |clipboard| clipboard.get_text()).ok()
}

/// Copy straight RGBA8 pixels (macOS and Linux; Windows uses
/// `clipboard_image`, which also publishes a PNG).
#[cfg(not(windows))]
pub fn set_image(pixels: &[u8], width: u32, height: u32) -> Result<(), String> {
    with(WRITE_WAITS_MS, |clipboard| {
        clipboard.set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: std::borrow::Cow::Borrowed(pixels),
        })
    })
    .map_err(|e| format!("Failed to copy image to clipboard: {e}"))
}

/// Drop the clipboard before the process exits. On Linux this hands what
/// UL copied to a running clipboard manager, so it can still be pasted.
pub fn release() {
    let taken = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(taken);
}
