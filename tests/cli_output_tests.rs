//! `--version` and `--help` reach a redirected stdout (a pipe here) with
//! nothing else on it. On Windows the GUI-subsystem binary attaches to the
//! parent console for this output, which used to drop the redirected handles.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs the app binary with `args`, stdout and stderr piped. Kills it if it
/// has not exited after 20 s, so a parse failure can never leave the tray app
/// running.
fn run(args: &[&str]) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_snipping-tool-ul"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start snipping-tool-ul");
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().expect("poll child").is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("snipping-tool-ul {args:?} did not exit");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().expect("collect output");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn version_prints_only_the_version_to_a_redirected_stdout() {
    let (code, stdout, _) = run(&["--version"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout.trim_end(),
        format!("snipping-tool-ul {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_reaches_a_redirected_stdout() {
    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Usage:"), "stdout was: {stdout:?}");
    assert!(stdout.contains("capture"), "stdout was: {stdout:?}");
    assert!(
        !stdout.contains("INFO"),
        "a log line reached stdout: {stdout:?}"
    );
}

#[test]
fn argument_errors_reach_a_redirected_stderr() {
    let (code, stdout, stderr) = run(&["--no-such-flag"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty(), "stdout was: {stdout:?}");
    assert!(stderr.contains("--no-such-flag"), "stderr was: {stderr:?}");
}
