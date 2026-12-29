//! Stop only at a complete packet boundary. Leave enough space for the
//! final seek index, and never create a file that cannot hold one image.
use crate::args::{Args, Region};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Cursor},
    path::PathBuf,
    time::Duration,
};
use ul_record::Matroska;

pub struct Output {
    path: PathBuf,
    region: Region,
    fps: u32,
    max_bytes: u64,
    movie: Option<Matroska<BufWriter<File>>>,
    pub written: u64,
    pub cut_at: Option<Duration>,
}

impl Output {
    pub fn new(args: &Args, region: Region) -> Self {
        Self {
            path: args.path.clone(),
            region,
            fps: args.fps,
            max_bytes: args.max_bytes.unwrap_or(u64::MAX),
            movie: None,
            written: 0,
            cut_at: None,
        }
    }

    fn open(&self, first_bytes: usize) -> io::Result<Matroska<BufWriter<File>>> {
        let (w, h) = (self.region.w, self.region.h);
        if self.max_bytes != u64::MAX {
            let header = Matroska::new(Cursor::new(Vec::new()), w, h, self.fps)?;
            if header.bound_after(first_bytes) > self.max_bytes {
                return Err(io::Error::other(
                    "first picture exceeds --max-mb. Choose a smaller region or a larger limit",
                ));
            }
        }
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let out = BufWriter::with_capacity(65536, options.open(&self.path)?);
        Matroska::new(out, w, h, self.fps)
    }

    pub fn packet(&mut self, pts: Duration, bytes: &[u8]) -> io::Result<()> {
        if self.movie.is_none() {
            self.movie = Some(self.open(bytes.len())?);
        }
        let movie = self.movie.as_mut().unwrap();
        if movie.bound_after(bytes.len()) > self.max_bytes {
            self.cut_at = Some(pts);
        } else {
            movie.write(pts, bytes)?;
            self.written += 1;
        }
        Ok(())
    }

    pub fn finish(self, duration: Duration) -> io::Result<u64> {
        let movie = self
            .movie
            .ok_or_else(|| io::Error::other("no frame was captured"))?;
        let out = movie.finish(duration)?;
        out.get_ref().sync_all()?;
        let size = out.get_ref().metadata()?.len();
        debug_assert!(size <= self.max_bytes);
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn capped() -> Output {
        Output {
            path: std::env::temp_dir().join(format!("ul-budget-{}.mkv", std::process::id())),
            region: Region {
                x: 0,
                y: 0,
                w: 320,
                h: 200,
            },
            fps: 60,
            max_bytes: 1_000_000,
            movie: None,
            written: 0,
            cut_at: None,
        }
    }

    #[test]
    fn first_picture_must_fit_and_late_path_conflicts_are_safe() {
        let mut output = capped();
        let error = output
            .packet(Duration::ZERO, &vec![1; 1_000_000])
            .unwrap_err();
        assert!(error.to_string().contains("--max-mb"));
        assert!(!output.path.try_exists().unwrap());
        // Simulate another process creating a file after argument validation.
        let mut file = File::create_new(&output.path).unwrap();
        io::Write::write_all(&mut file, b"other recording").unwrap();
        drop(file);
        let error = output.packet(Duration::ZERO, &[1, 0, 1]).unwrap_err();
        let data = fs::read(&output.path).unwrap();
        fs::remove_file(&output.path).unwrap();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(data, b"other recording");
    }
}
