//! Optional in-process verifier for long recordings. No pixel data is
//! piped between processes and no uncompressed movie is stored on disk.
#![allow(dead_code, clippy::too_many_arguments)]
#[path = "../../examples/desktop/art.rs"]
mod art;
#[path = "../../examples/desktop/fixture.rs"]
mod fixture;
use art::Image;
use fixture::{Mode, Scene, EH, EW, H, W, X, Y};
use std::{
    env,
    ffi::{c_char, c_int, c_void, CString},
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    slice,
};

type Visitor = unsafe extern "C" fn(*mut c_void, *const u8, c_int, c_int, c_int) -> c_int;

unsafe extern "C" {
    fn read_video(path: *const c_char, check: Visitor, user: *mut c_void) -> c_int;
}

struct Reference {
    scene: Scene,
    current: Image,
    previous: Image,
    markers: Vec<u8>,
    updates: usize,
}

unsafe extern "C" fn verify(
    ptr: *mut c_void,
    pixels: *const u8,
    pitch: c_int,
    width: c_int,
    height: c_int,
) -> c_int {
    // SAFETY: read_video invokes us synchronously on this thread with the
    // same live Reference and keeps the decoded AVFrame alive for the call.
    let r = unsafe { &mut *ptr.cast::<Reference>() };
    let (x, y, _, _) = r.scene.area();
    let (w, h) = (width as usize, height as usize);
    let (left, top) = match (w, h) {
        (W, H) => (0, 0),
        (1920, 1080) => (x, y),
        _ => return 0,
    };
    if pixels.is_null() || pitch < width * 4 {
        return 0;
    }
    let row = |i: usize| {
        // SAFETY: the decoder supplied a BGR0 frame of validated width and
        // height. Only active pixels in rows 0..h are accessed.
        unsafe { slice::from_raw_parts(pixels.add(i * pitch as usize), w * 4) }
    };
    let start = (x - left) * 4;
    let marker = &row(y - top)[start..start + 12];
    let id = u32::from_le_bytes([marker[0], marker[1], marker[2], 0]) as usize;
    for p in marker.as_chunks::<4>().0 {
        r.markers.extend_from_slice(&p[..3]);
    }
    r.scene.render(id, &mut r.current);
    let mut changed = r.markers.len() == 9;
    for dy in 0..h {
        let pos = ((top + dy) * W + left) * 4;
        let current = &mut r.current.data[pos..pos + w * 4];
        let actual = row(dy);
        if actual != current {
            let mismatch = actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(current.as_chunks::<4>().0)
                .position(|(a, b)| a[..3] != b[..3]);
            if let Some(dx) = mismatch {
                eprintln!(
                    "Pixel mismatch at ({dx},{dy}), frame {}, ID {id}",
                    r.markers.len() / 9 - 1
                );
                return 0;
            }
        }
        // Both images have the marker cleared before temporal comparison.
        if top + dy == y {
            current[start..start + 12].fill(0);
        }
        changed = changed || current != &r.previous.data[pos..pos + w * 4];
    }
    r.updates += usize::from(changed);
    std::mem::swap(&mut r.previous, &mut r.current);
    1
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() != 3 {
        return Err("Expected VIDEO MODE HZ".into());
    }
    let path = CString::new(args[0].as_bytes())?;
    let mode = Mode::parse(&args[1].to_string_lossy());
    let hz = args[2].to_string_lossy().parse::<usize>()?;
    if !(1..=240).contains(&hz) {
        return Err("Invalid refresh rate".into());
    }
    let mut expected = Reference {
        scene: Scene::new(mode, hz),
        current: Image::new(W, H, 0),
        previous: Image::new(W, H, 0),
        markers: Vec::new(),
        updates: 0,
    };
    // SAFETY: decoder neither takes ownership of the path nor retains the
    // callback context. Its sole callback validates one live AVFrame.
    let error = unsafe {
        read_video(
            path.as_ptr(),
            verify,
            (&mut expected as *mut Reference).cast(),
        )
    };
    if error != 0 || expected.markers.is_empty() {
        return Err("Full RGB audit failed".into());
    }
    let mut out = io::stdout().lock();
    out.write_all(&(expected.updates as u64).to_le_bytes())?;
    out.write_all(&expected.markers)?;
    Ok(())
}
