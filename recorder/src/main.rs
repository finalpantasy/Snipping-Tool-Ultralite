mod args;
mod capture;
mod clock;
mod output;
mod record;

use args::Args;
use capture::Device;
use std::{
    io,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Instant,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
fn stop_handler() -> Result<()> {
    extern "C" fn stop(_: i32) {
        STOP.store(true, Ordering::Relaxed);
    }
    // SAFETY: the process owns these handlers. The callback only stores a
    // lock-free atomic flag, leaving all file I/O to the recording thread.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM] {
            if libc::signal(signal, stop as *const () as libc::sighandler_t) == libc::SIG_ERR {
                return Err(io::Error::last_os_error().into());
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn stop_handler() -> Result<()> {
    use windows_sys::Win32::System::Console::{
        SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT,
    };
    unsafe extern "system" fn handler(event: u32) -> i32 {
        if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
            STOP.store(true, Ordering::Relaxed);
            1
        } else {
            0
        }
    }
    // SAFETY: the static function has the Win32 handler ABI.
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

fn run() -> Result<()> {
    let Some(args) = Args::read()? else {
        return Ok(());
    };
    if args.confirm {
        println!(
            "Record the primary screen at {} fps to {}.\nPress Enter to start or Ctrl+C to cancel.",
            args.fps,
            args.path.display()
        );
        if io::stdin().read_line(&mut String::new())? == 0 {
            return Ok(());
        }
    }
    let request = Instant::now();
    stop_handler()?;
    let (device, region) = Device::open(args.region, args.cursor)?;
    #[cfg(windows)]
    let device = if args.dxgi {
        device.with_duplication()?
    } else {
        device
    };
    if args.limit.is_none() {
        thread::spawn(|| {
            let _ = io::stdin().read_line(&mut String::new());
            STOP.store(true, Ordering::Relaxed);
        });
    }
    record::run(device, region, &args, request)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ul-record: {error}");
            ExitCode::FAILURE
        }
    }
}
