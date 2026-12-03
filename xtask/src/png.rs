use crate::Res;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// Reads the PNG signature and IHDR width/height (the first 24 bytes).
/// With `--expect WxH` prints "captured W x H" and exits 1 on a mismatch;
/// without it prints "captured W H".
pub fn run(file: &Path, expect: Option<&str>) -> Res<ExitCode> {
    let mut buf = Vec::with_capacity(24);
    std::fs::File::open(file)
        .map_err(|e| format!("open {}: {e}", file.display()))?
        .take(24)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {e}", file.display()))?;
    if buf.len() < 24 || buf[..8] != SIG {
        return Err(format!("{} is not a PNG", file.display()));
    }
    let w = u32::from_be_bytes(buf[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(buf[20..24].try_into().unwrap());
    match expect {
        None => {
            println!("captured {w} {h}");
            Ok(ExitCode::SUCCESS)
        }
        Some(spec) => {
            let (ew, eh) = spec
                .split_once(['x', 'X'])
                .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
                .ok_or_else(|| format!("bad --expect value {spec:?}, want WxH"))?;
            println!("captured {w} x {h}");
            if (w, h) == (ew, eh) {
                Ok(ExitCode::SUCCESS)
            } else {
                eprintln!("expected {ew}x{eh}");
                Ok(ExitCode::from(1))
            }
        }
    }
}
