use std::{fs, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ul-record"))
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap()
}

#[test]
fn help_is_available_without_a_desktop() {
    let result = run(&["--help"]);
    assert!(result.status.success());
    let help = String::from_utf8(result.stdout).unwrap();
    for opt in ["--seconds", "--region", "--fps", "--cursor"] {
        assert!(help.contains(opt));
    }
}

#[test]
fn invalid_options_are_rejected_before_capture() {
    for arg in [
        ["--fps", "0"],
        ["--fps", "241"],
        ["--region", "0,0,0,1"],
        ["--region", "1,2,3"],
        ["--seconds", "0"],
        ["--seconds", "-3"],
        ["--max-mb", "0"],
        ["--max-mb", "18446744073709551615"],
        ["--unknown", "true"],
    ] {
        let out = run(&["test.mkv", arg[0], arg[1]]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains(arg[0]));
    }
}

#[test]
fn never_overwrite_a_recording() {
    let path = std::env::temp_dir().join(format!("ul-sentinel-{}.mkv", std::process::id()));
    fs::write(&path, b"saved").unwrap();
    let out = run(&[path.to_str().unwrap(), "--seconds", "1"]);
    let saved = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(saved, b"saved");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("exists"));
}

#[test]
fn help_explains_optional_performance_log_and_platform() {
    let result = run(&["--help"]);
    let help = String::from_utf8(result.stdout).unwrap();
    assert!(help.contains("--stats"));
    assert!(help.contains("--max-mb"));
    assert_eq!(help.contains("--dxgi"), cfg!(windows));
}

#[cfg(windows)]
#[test]
fn cursor_requires_the_gdi_backend() {
    let result = run(&["--cursor", "--dxgi"]);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("--cursor") && error.contains("--dxgi"));
}
