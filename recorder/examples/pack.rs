//! File-to-file comparison harness. Uses every source pixel on every tick.
//! There are no damage notifications or platform-specific capture fast paths.
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Read},
    time::{Duration, Instant},
};
use ul_record::{Encoder, Frame, Matroska, Rect};

fn main() -> io::Result<()> {
    let args = std::env::args_os().collect::<Vec<_>>();
    assert_eq!(args.len(), 3, "pack frames.bgr0 output.mkv");
    let mut input = File::open(&args[1])?;
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&args[2])?;
    let (w, h) = (3840, 2160);
    let bytes = w * h * 4;
    let len = input.metadata()?.len() as usize;
    assert!(len > 0 && len.is_multiple_of(bytes));
    let count = len / bytes;
    let mut encoder = Encoder::new(w, h);
    let mut movie = Matroska::new(BufWriter::new(file), w, h, 60)?;
    let mut previous = vec![0; bytes];
    let mut image = vec![0; bytes];
    let mut elapsed = Duration::ZERO;
    for i in 0..count {
        input.read_exact(&mut image)?;
        let start = Instant::now();
        let frame = if i % 1800 == 0 {
            Frame::Key(&image)
        } else {
            Frame::Delta {
                previous: &previous,
                area: Rect::screen(w, h),
                pixels: &image,
            }
        };
        movie.write(
            Duration::from_secs_f64(i as f64 / 60.0),
            encoder.encode(frame)?,
        )?;
        std::mem::swap(&mut previous, &mut image);
        elapsed += start.elapsed();
    }
    let out = movie.finish(Duration::from_secs_f64(count as f64 / 60.0))?;
    out.get_ref().sync_all()?;
    eprintln!(
        "Full-frame analysis, compression and mux, excluding input reads: {:.1} fps",
        count as f64 / elapsed.as_secs_f64()
    );
    Ok(())
}
