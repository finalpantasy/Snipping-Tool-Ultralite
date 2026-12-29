use crate::Result;
use std::{
    env,
    ffi::OsString,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const HELP: &str = "Snipping Tool UL · lossless recorder

ul-record [output.mkv] [--seconds N] [--fps N] [--max-mb N] [--region X,Y,W,H] [--cursor] [--stats]

  --seconds N       Stop after N seconds. Otherwise press Enter to stop.
  --fps N           Requested rate (1–240, default 60).
  --max-mb N        Stop before the saved file exceeds N decimal megabytes.
  --region X,Y,W,H  Physical pixels. Default is the primary screen.
  --cursor          Include the mouse pointer.
  --stats           Print capture timing and byte counts as JSON on stderr.
  --help            Show this help without opening the display.

Creates a new, silent ZMBV video. Existing files are never replaced.
Launch without arguments for interactive recording in the current folder.";

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
}

impl Region {
    pub fn contains(self, area: Self) -> bool {
        area.x >= self.x
            && area.y >= self.y
            && area.x as i64 + area.w as i64 <= self.x as i64 + self.w as i64
            && area.y as i64 + area.h as i64 <= self.y as i64 + self.h as i64
    }
}

fn parse_region(s: &str) -> Result<Region> {
    let parts = s.split(',').collect::<Vec<_>>();
    if let [x, y, w, h] = &parts[..] {
        let r = Region {
            x: x.parse()?,
            y: y.parse()?,
            w: w.parse()?,
            h: h.parse()?,
        };
        if ul_record::valid_dimensions(r.w, r.h) {
            return Ok(r);
        }
    }
    Err("invalid dimensions".into())
}

pub struct Args {
    pub path: PathBuf,
    pub fps: u32,
    pub limit: Option<Duration>,
    pub max_bytes: Option<u64>,
    pub region: Option<Region>,
    #[cfg(windows)]
    pub dxgi: bool,
    pub cursor: bool,
    pub stats: bool,
    pub confirm: bool,
}

impl Args {
    pub fn read() -> Result<Option<Self>> {
        let mut args = env::args_os().skip(1).peekable();
        let confirm = args.peek().is_none();
        let mut fps = 60;
        let mut limit = None;
        let mut max_bytes = None;
        let mut region = None;
        #[cfg(windows)]
        let mut dxgi = false;
        let mut cursor = false;
        let mut stats = false;
        let mut output = None;
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or_else(|| format!("Missing value for {}", arg.to_string_lossy()))
            };
            match arg.to_str() {
                Some("-h" | "--help") => {
                    println!("{HELP}");
                    #[cfg(windows)]
                    println!("\n  --dxgi            Experimental Desktop Duplication. Use one unrotated display without --cursor.");
                    return Ok(None);
                }
                #[cfg(windows)]
                Some("--dxgi") => dxgi = true,
                Some("--cursor") => cursor = true,
                Some("--stats") => stats = true,
                Some("--max-mb") => {
                    let limit = value()?
                        .parse::<u64>()
                        .ok()
                        .filter(|&n| n > 0)
                        .and_then(|n| n.checked_mul(1_000_000))
                        .ok_or("--max-mb requires a positive integer within range")?;
                    max_bytes = Some(limit);
                }
                Some("--seconds") => {
                    let secs = value()?
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=86400).contains(n))
                        .ok_or("--seconds must be between 1 and 86400")?;
                    limit = Some(Duration::from_secs(secs));
                }
                Some("--fps") => {
                    fps = value()?
                        .parse()
                        .ok()
                        .filter(|n| (1..=240).contains(n))
                        .ok_or("--fps must be between 1 and 240")?;
                }
                Some("--region") => {
                    region = Some(parse_region(&value()?).map_err(|_| "Expected --region X,Y,W,H")?)
                }
                Some(s) if s.starts_with('-') => {
                    return Err(format!("Unknown option {s}. See --help.").into())
                }
                _ if output.is_none() => output = Some(arg),
                _ => return Err("Supply a single output file. See --help.".into()),
            }
        }
        #[cfg(windows)]
        if dxgi && cursor {
            return Err("Use --cursor without --dxgi to include the pointer".into());
        }
        let default = || -> OsString {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            format!("Recording-{stamp}.mkv").into()
        };
        let path = PathBuf::from(output.unwrap_or_else(default));
        if path.try_exists()? {
            return Err(format!("{} already exists", path.display()).into());
        }
        Ok(Some(Self {
            path,
            fps,
            limit,
            max_bytes,
            region,
            #[cfg(windows)]
            dxgi,
            cursor,
            stats,
            confirm,
        }))
    }
}
