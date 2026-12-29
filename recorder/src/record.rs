//! Keep readback, motion analysis and compression/file I/O on separate
//! threads. Three screen surfaces bound capture memory. The other queue is
//! limited by both job count and uncompressed bytes to handle scene cuts.
use crate::{
    args::{Args, Region},
    capture::{patch, Device, Surface},
    clock::{slot_at, time_of, Timing},
    output::Output,
    Result, STOP,
};
use std::{
    io::{self, Write},
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use ul_record::{Compressor, Differ, Job, Rect};

// A patch may have touched only a fraction of the shared mapping. Track
// whether all its pages have been used, independently of their content.
struct Buffer {
    surface: Surface,
    primed: bool,
}

impl Buffer {
    fn bytes(&self) -> &[u8] {
        self.surface.bytes()
    }

    fn copy_from(&mut self, other: &Self) {
        self.surface.bytes_mut().copy_from_slice(other.bytes());
        self.primed = true;
    }
}

enum Work {
    Key(Duration, Buffer),
    Delta(Duration, Job),
}

struct Sample {
    buffer: Buffer,
    area: Rect,
    pts: Duration,
}

fn disconnected<T>(_: T) -> io::Error {
    io::Error::other("recording worker stopped")
}

fn compress(
    mut output: Output,
    pool: SyncSender<Buffer>,
    work: Receiver<Work>,
    recycle: SyncSender<(usize, Job)>,
) -> io::Result<(Output, Timing)> {
    let mut compressor = Compressor::default();
    let mut timing = Timing::default();
    for packet in work {
        let begin = Instant::now();
        match packet {
            Work::Key(pts, surface) => {
                let data = if output.cut_at.is_none() {
                    Some(compressor.key(surface.bytes())?)
                } else {
                    None
                };
                pool.send(surface).map_err(disconnected)?;
                if let Some(bytes) = data {
                    output.packet(pts, bytes)?;
                }
            }
            Work::Delta(pts, job) => {
                if output.cut_at.is_none() {
                    output.packet(pts, compressor.delta(&job)?)?;
                }
                let charge = job.charge();
                let spare = if job.capacity() > 2 * 1024 * 1024 {
                    Job::default()
                } else {
                    job
                };
                let _ = recycle.send((charge, spare));
            }
        }
        if output.cut_at.is_some() {
            // Drain any in-flight work without compressing or writing it.
            STOP.store(true, Ordering::Relaxed);
        }
        timing.add(begin.elapsed());
    }
    Ok((output, timing))
}

const MAX_JOBS: usize = 16;
const BACKLOG: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct KeySchedule {
    next: Duration,
    deferred: bool,
}

impl KeySchedule {
    fn due(&mut self, pts: Duration, primed: bool) -> bool {
        if pts < self.next {
            return false;
        }
        // Give the other buffer one turn before expanding a small patch
        // into a full desktop. Encode this sample as a delta in the meantime.
        if !self.next.is_zero() && !primed && !self.deferred {
            self.deferred = true;
            return false;
        }
        true
    }

    fn sent(&mut self, pts: Duration) {
        self.next = pts + Duration::from_secs(30);
        self.deferred = false;
    }
}

// Some applications keep invalidating an unchanged rectangle. Check the
// active rows, even on the sample where a periodic key would be due.
fn same_pixels(previous: &[u8], current: &[u8], area: Rect, width: usize) -> bool {
    let stride = area.w * 4;
    let start = (area.y * width + area.x) * 4;
    if area.w == width {
        let len = stride * area.h;
        return previous[start..start + len] == current[..len];
    }
    (0..area.h).all(|row| {
        let pos = start + row * width * 4;
        previous[pos..pos + stride] == current[row * stride..(row + 1) * stride]
    })
}

fn make_key(
    prev: &mut Buffer,
    buffer: &mut Buffer,
    area: Rect,
    r: Region,
    differ: &mut Differ,
) -> io::Result<()> {
    // Keep the reference and the owned key identical, even when the
    // capture API supplied only a partial patch of the current screen.
    if area == Rect::screen(r.w, r.h) {
        prev.copy_from(buffer);
    } else {
        patch(&mut prev.surface, &buffer.surface, area, r.w);
        buffer.copy_from(prev);
    }
    differ.key(buffer.bytes())
}

fn analyze(
    r: Region,
    mut prev: Buffer,
    samples: Receiver<Sample>,
    free: SyncSender<Buffer>,
    work: SyncSender<Work>,
    recycled: Receiver<(usize, Job)>,
) -> io::Result<Timing> {
    let mut differ = Differ::new(r.w, r.h);
    let mut timing = Timing::default();
    let mut pending = 0;
    let mut bytes = 0;
    let mut keys = KeySchedule::default();
    let mut hold = None;
    let full = Rect::screen(r.w, r.h);
    for Sample {
        mut buffer,
        area,
        pts,
    } in samples
    {
        let begin = Instant::now();
        // Between refreshes the delta analysis itself detects repeats.
        if area.w == 0
            || (pts >= keys.next
                && pts != Duration::ZERO
                && same_pixels(prev.bytes(), buffer.bytes(), area, r.w))
        {
            free.send(buffer).map_err(disconnected)?;
            hold = Some(pts);
            timing.add(begin.elapsed());
            continue;
        }
        if keys.due(pts, buffer.primed) {
            keys.sent(pts);
            hold = None;
            make_key(&mut prev, &mut buffer, area, r, &mut differ)?;
            work.send(Work::Key(pts, buffer)).map_err(disconnected)?;
            timing.add(begin.elapsed());
            continue;
        }
        let next = if pending >= MAX_JOBS || bytes >= BACKLOG {
            Some(recycled.recv().map_err(disconnected)?)
        } else {
            recycled.try_recv().ok()
        };
        let mut job = if let Some((charge, job)) = next {
            pending -= 1;
            bytes -= charge;
            job
        } else {
            Job::default()
        };
        let begin = Instant::now();
        let pixels = &buffer.bytes()[..area.w * area.h * 4];
        let fits = if area == full {
            differ.delta_bounded(prev.bytes(), area, pixels, &mut job, differ.delta_budget())?
        } else {
            differ.update_patch(prev.surface.bytes_mut(), area, pixels, &mut job)?
        };
        if !fits {
            // A large scene cut can otherwise queue another screen's worth
            // of XOR bytes. Reuse the captured surface as a new reference.
            drop(job);
            keys.sent(pts);
            hold = None;
            make_key(&mut prev, &mut buffer, area, r, &mut differ)?;
            work.send(Work::Key(pts, buffer)).map_err(disconnected)?;
            timing.add(begin.elapsed());
            continue;
        }
        if job.is_repeat() {
            free.send(buffer).map_err(disconnected)?;
            hold = Some(pts);
            timing.add(begin.elapsed());
            continue;
        }
        hold = None;
        if area == full {
            std::mem::swap(&mut prev, &mut buffer);
        }
        free.send(buffer).map_err(disconnected)?;
        timing.add(begin.elapsed());
        bytes += job.charge();
        pending += 1;
        work.send(Work::Delta(pts, job)).map_err(disconnected)?;
    }
    if let Some(pts) = hold {
        // An explicit last sample preserves a trailing pause even in
        // players that ignore the segment duration. No new screen read.
        let mut job = Job::default();
        differ.delta(prev.bytes(), Rect::screen(0, 0), &[], &mut job)?;
        work.send(Work::Delta(pts, job)).map_err(disconnected)?;
    }
    Ok(timing)
}

#[derive(Default)]
struct Session {
    frames: u64,
    duration: Duration,
    first: Duration,
    read: Timing,
    max_gap: Duration,
    gap_read: Duration,
    gap_wait: Duration,
    gap_at: Duration,
    pixels: u64,
}

impl Session {
    fn capture(
        &mut self,
        device: &mut Device,
        r: Region,
        args: &Args,
        request: Instant,
        available: &Receiver<Buffer>,
        samples: SyncSender<Sample>,
    ) -> Result<()> {
        let mut next = 0;
        let mut start = Instant::now();
        let mut last = Duration::ZERO;
        loop {
            let due = time_of(next, args.fps);
            let now = start.elapsed();
            if self.frames != 0 {
                if let Some(limit) = args.limit {
                    if now >= limit {
                        self.duration = limit;
                        break;
                    }
                }
                if STOP.load(Ordering::Relaxed) {
                    self.duration = now;
                    break;
                }
            }
            if now < due {
                thread::sleep((due - now).min(Duration::from_millis(25)));
                continue;
            }
            // If all surfaces are busy, skip expired slots. Do not substitute
            // a stale frame or shorten playback to hide a stall.
            let mut buffer = available.recv().map_err(disconnected)?;
            let before = Instant::now();
            let elapsed = before - start;
            if self.frames != 0 && args.limit.is_some_and(|t| elapsed >= t) {
                self.duration = args.limit.unwrap();
                break;
            }
            // Stop may have been requested while all surfaces were busy.
            if self.frames != 0 && STOP.load(Ordering::Relaxed) {
                self.duration = elapsed;
                break;
            }
            let slot = if self.frames == 0 {
                0
            } else {
                slot_at(elapsed, args.fps)
            };
            let area = device.read(&mut buffer.surface, self.frames == 0)?;
            buffer.primed |= area == Rect::screen(r.w, r.h);
            let acquired = Instant::now();
            if self.frames == 0 {
                // The requested duration starts when the first image exists.
                // Report setup and its first read separately as first_ms.
                start = acquired;
                self.first = acquired - request;
            }
            self.read.add(acquired - before);
            self.pixels += (area.w * area.h) as u64;
            let done = acquired - start;
            if done - last > self.max_gap {
                self.max_gap = done - last;
                self.gap_read = acquired - before;
                self.gap_wait = elapsed - now;
                self.gap_at = last;
            }
            last = done;
            self.duration = time_of(slot + 1, args.fps);
            samples
                .send(Sample {
                    buffer,
                    area,
                    pts: time_of(slot, args.fps),
                })
                .map_err(disconnected)?;
            self.frames += 1;
            next = slot + 1;
            if self.frames == 1 {
                let stop = if args.limit.is_some() {
                    "Ctrl+C to stop early"
                } else {
                    "Enter to stop"
                };
                writeln!(
                    io::stdout(),
                    "Recording {}x{} at up to {} fps  ·  {stop}",
                    r.w,
                    r.h,
                    args.fps
                )?;
            }
        }
        Ok(())
    }
}

pub fn run(mut device: Device, r: Region, args: &Args, request: Instant) -> Result<()> {
    let (free, available) = mpsc::sync_channel(3);
    let (samples, inbox) = mpsc::sync_channel(2);
    let (work, packets) = mpsc::sync_channel(MAX_JOBS);
    let (recycle, recycled) = mpsc::sync_channel(MAX_JOBS);
    let pool = [device.surface()?, device.surface()?, device.surface()?];
    #[cfg(target_os = "linux")]
    let pool = {
        let mut pool = pool;
        // The first image and its reference touch every page. The next
        // read is usually a small patch, so its pages can be faulted in on
        // demand. Limit startup work for a process pinned to one CPU.
        if thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            thread::scope(|scope| {
                for buffer in &mut pool[..2] {
                    scope.spawn(|| buffer.warm());
                }
            });
        } else {
            for buffer in &mut pool[..2] {
                buffer.warm();
            }
        }
        pool
    };
    let [prev, a, b] = pool.map(|surface| Buffer {
        surface,
        primed: false,
    });
    for buffer in [a, b] {
        free.send(buffer).map_err(disconnected)?;
    }
    let pool = free.clone();
    let output = Output::new(args, r);
    let writer = thread::spawn(move || compress(output, pool, packets, recycle));
    let analysis = thread::spawn(move || analyze(r, prev, inbox, free, work, recycled));
    let mut session = Session::default();
    let result = session.capture(&mut device, r, args, request, &available, samples);
    let stop = Instant::now();
    // Always drain and join both threads before releasing the display or
    // returning an error. Report the original I/O error if a queue closed.
    let delta = analysis.join();
    let (output, z) = writer.join().map_err(|_| "compression worker panicked")??;
    if session.frames == 0 {
        return result;
    }
    let frames = output.written;
    let duration = output.cut_at.unwrap_or(session.duration);
    let capped = output.cut_at.is_some();
    let bytes = output.finish(duration)?;
    let stop_ms = stop.elapsed().as_secs_f64() * 1000.0;
    let analysis = delta.map_err(|_| "analysis worker panicked")??;
    result?;

    let (w, h) = (r.w, r.h);
    let seconds = duration.as_secs_f64();
    let capture_seconds = session.duration.as_secs_f64();
    let samples = session.frames;
    let held = samples - z.count();
    let discarded = z.count() - frames;
    if capped {
        eprintln!("Size limit reached. Saved through the last complete frame.");
    }
    let slots = (session.duration.as_nanos() * args.fps as u128).div_ceil(1_000_000_000) as u64;
    let missed = slots.saturating_sub(samples);
    let first_ms = session.first.as_secs_f64() * 1e3;
    let gap_ms = session.max_gap.as_secs_f64() * 1e3;
    let gap_read = session.gap_read.as_secs_f64() * 1e3;
    let gap_wait = session.gap_wait.as_secs_f64() * 1e3;
    let gap_at = session.gap_at.as_secs_f64();
    let read_pct = 100.0 * session.pixels as f64 / (w * h) as f64 / samples as f64;
    let rate = samples as f64 / capture_seconds;
    let megabytes = bytes as f64 / 1e6;
    eprintln!(
        "Saved {}  ·  {frames} frames in {seconds:.3}s  ·  {rate:.3} samples/s  ·  \
         {held} unchanged  ·  {missed} missed  ·  {megabytes:.2} MB",
        args.path.display()
    );
    if args.stats {
        let fps = args.fps;
        let capture = session.read.summary("capture");
        let analyze = analysis.summary("analyze");
        let compress = z.summary("compress");
        eprintln!(
            "UL_STATS {{\"width\":{w},\"height\":{h},\"fps\":{fps},\
             \"seconds\":{seconds:.6},\"capture_seconds\":{capture_seconds:.6},\
             \"samples\":{samples},\"capped\":{capped},\"discarded\":{discarded},\
             \"frames\":{frames},\"held\":{held},\"missed\":{missed},\"bytes\":{bytes},\
             \"first_ms\":{first_ms:.3},\"stop_ms\":{stop_ms:.3},\
             \"max_gap_ms\":{gap_ms:.3},\"read_pct\":{read_pct:.3},\
             \"gap_read_ms\":{gap_read:.3},\"gap_wait_ms\":{gap_wait:.3},\
             \"gap_at_s\":{gap_at:.3},{capture},{analyze},{compress}}}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_can_wait_for_one_buffer_but_a_first_frame_cannot() {
        let mut keys = KeySchedule::default();
        assert!(keys.due(Duration::ZERO, false));
        keys.sent(Duration::ZERO);
        assert!(!keys.due(Duration::from_secs(29), true));
        assert!(!keys.due(Duration::from_secs(30), false));
        let next = Duration::from_millis(30_017);
        assert!(keys.due(next, true));
        keys.sent(next);

        // Never wait a second time, even if the preferred buffer is busy.
        assert!(!keys.due(Duration::from_secs(61), false));
        assert!(keys.due(Duration::from_millis(61_017), false));
        keys.sent(Duration::from_millis(61_017));
        assert!(keys.due(Duration::from_secs(92), true));

        // A scene cut can send an unscheduled key and reset the deadline.
        keys.sent(Duration::from_secs(93));
        assert!(!keys.due(Duration::from_secs(122), true));
        assert!(keys.due(Duration::from_secs(123), true));
    }

    #[test]
    fn repainting_the_same_pixels_at_the_refresh_deadline_stays_idle() {
        let (w, h) = (35, 19);
        let image: Vec<u8> = (0..w * h * 4).map(|i| i as u8).collect();
        assert!(same_pixels(&image, &image, Rect::screen(w, h), w));
        let area = Rect {
            x: 16,
            y: 16,
            w: 19,
            h: 3,
        };
        let mut patch = Vec::new();
        for row in 16..h {
            patch.extend_from_slice(&image[(row * w + 16) * 4..(row + 1) * w * 4]);
        }
        assert!(same_pixels(&image, &patch, area, w));
        patch[area.w * area.h * 4 - 2] ^= 1;
        assert!(!same_pixels(&image, &patch, area, w));
    }
}
