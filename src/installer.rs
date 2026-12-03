//! Portable distribution: no implicit installation or process termination.
pub fn show_error(message: &str) {
    eprintln!("Snipping Tool UL: {message}");
    // The tray build has no console, so stderr alone would say nothing.
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Console::GetConsoleWindow;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        if GetConsoleWindow().is_invalid() {
            MessageBoxW(
                windows::Win32::Foundation::HWND::default(),
                &windows::core::HSTRING::from(message),
                windows::core::w!("Snipping Tool UL"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
