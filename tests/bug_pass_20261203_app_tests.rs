use snipping_tool_ul::cli::Cli;
use snipping_tool_ul::countdown::is_cancel_click;
use winit::event::{ElementState, MouseButton};

#[test]
fn a_left_click_on_the_countdown_cancels_it() {
    assert!(is_cancel_click(ElementState::Pressed, MouseButton::Left));
    assert!(!is_cancel_click(ElementState::Released, MouseButton::Left));
    assert!(!is_cancel_click(ElementState::Pressed, MouseButton::Right));
}

fn parse(args: &[&str]) -> (bool, Result<Cli, clap::error::ErrorKind>) {
    let mut attached = false;
    let result =
        Cli::parse_from_or_else(args.iter().copied(), || attached = true).map_err(|e| e.kind());
    (attached, result)
}

#[test]
fn help_version_and_argument_errors_get_a_console_before_clap_prints() {
    let (attached, result) = parse(&["snipping-tool-ul", "--help"]);
    assert!(attached);
    assert_eq!(result.err(), Some(clap::error::ErrorKind::DisplayHelp));

    let (attached, result) = parse(&["snipping-tool-ul", "--version"]);
    assert!(attached);
    assert_eq!(result.err(), Some(clap::error::ErrorKind::DisplayVersion));

    let (attached, result) = parse(&["snipping-tool-ul", "captur"]);
    assert!(attached);
    assert!(result.is_err());

    let (attached, result) = parse(&["snipping-tool-ul", "capture", "--region", "abc"]);
    assert!(attached);
    assert!(result.is_err());
}

#[test]
fn tray_launches_stay_console_free() {
    let (attached, result) = parse(&["snipping-tool-ul", "--background"]);
    assert!(!attached);
    let cli = result.ok().unwrap();
    assert!(cli.background && cli.command.is_none());

    let (attached, result) = parse(&["snipping-tool-ul"]);
    assert!(!attached);
    assert!(result.is_ok());
}
