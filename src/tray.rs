use crate::i18n::{tr, trf};
use std::cell::RefCell;
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};

pub struct TrayState {
    pub capture_id: tray_icon::menu::MenuId,
    capture_item: MenuItem,
    /// Snips the previous area again; with no previous snip, a normal capture.
    pub repeat_id: tray_icon::menu::MenuId,
    repeat_item: MenuItem,
    pub window_capture_id: tray_icon::menu::MenuId,
    window_capture_item: MenuItem,
    delay_items: [MenuItem; 3],
    history_item: MenuItem,
    settings_item: MenuItem,
    about_item: MenuItem,
    quit_item: MenuItem,
    update_item: Option<MenuItem>,
    update_version: String,
    capture_hotkey: RefCell<Option<String>>,
    repeat_hotkey: RefCell<Option<String>>,
    /// Starts or stops a voice note (Windows).
    pub voice_id: Option<tray_icon::menu::MenuId>,
    voice_item: Option<MenuItem>,
    voice_hotkey: RefCell<Option<String>>,
    voice_recording: std::cell::Cell<bool>,
    /// Starts or stops a Windows screen recording.
    pub video_id: Option<tray_icon::menu::MenuId>,
    video_item: Option<MenuItem>,
    video_hotkey: RefCell<Option<String>>,
    video_recording: std::cell::Cell<bool>,
    pub video_pause_id: Option<tray_icon::menu::MenuId>,
    video_pause_item: Option<MenuItem>,
    video_pause_enabled: std::cell::Cell<bool>,
    video_paused: std::cell::Cell<bool>,
    pub delay_3_id: tray_icon::menu::MenuId,
    pub delay_5_id: tray_icon::menu::MenuId,
    pub delay_10_id: tray_icon::menu::MenuId,
    pub history_id: tray_icon::menu::MenuId,
    pub autostart_id: tray_icon::menu::MenuId,
    pub autostart_check: tray_icon::menu::CheckMenuItem,
    pub settings_id: tray_icon::menu::MenuId,
    pub about_id: tray_icon::menu::MenuId,
    pub quit_id: tray_icon::menu::MenuId,
    /// Set once the weekly check finds a newer release.
    pub update_id: Option<tray_icon::menu::MenuId>,
    menu: Menu,
    pub _tray: tray_icon::TrayIcon,
}

pub fn create_tray() -> Result<TrayState, String> {
    // Prepared pixels: no runtime SVG parsing, PNG decoding or icon rasterization.
    let icon = Icon::from_rgba(tray_rgba(system_taskbar_is_light()).to_vec(), 32, 32)
        .map_err(|e| e.to_string())?;

    // Create menu with Capture, About, Quit
    let menu = Menu::new();
    let capture_item = MenuItem::new(tr("Capture screenshot"), true, None);
    let repeat_item = MenuItem::new(tr("Snip same area again"), true, None);
    let window_capture_item = MenuItem::new(tr("Capture Window"), true, None);
    let delay_3_item = MenuItem::new(tr("Capture in 3s"), true, None);
    let delay_5_item = MenuItem::new(tr("Capture in 5s"), true, None);
    let delay_10_item = MenuItem::new(tr("Capture in 10s"), true, None);
    let voice_item = cfg!(windows).then(|| MenuItem::new(voice_text(None, false), true, None));
    let video_item = cfg!(windows).then(|| MenuItem::new(video_text(None, false), true, None));
    let video_pause_item =
        cfg!(windows).then(|| MenuItem::new(video_pause_text(false), false, None));
    let history_item = MenuItem::new(tr("History"), true, None);
    let autostart_item = CheckMenuItem::new(
        tr("Start on login"),
        true,
        crate::autostart::is_enabled(),
        None,
    );
    let settings_item = MenuItem::new(tr("Settings"), true, None);
    let about_item = MenuItem::new(tr("About"), true, None);
    let quit_item = MenuItem::new(tr("Quit"), true, None);
    let capture_id = capture_item.id().clone();
    let repeat_id = repeat_item.id().clone();
    let window_capture_id = window_capture_item.id().clone();
    let delay_3_id = delay_3_item.id().clone();
    let delay_5_id = delay_5_item.id().clone();
    let delay_10_id = delay_10_item.id().clone();
    let voice_id = voice_item.as_ref().map(|item| item.id().clone());
    let video_id = video_item.as_ref().map(|item| item.id().clone());
    let video_pause_id = video_pause_item.as_ref().map(|item| item.id().clone());
    let history_id = history_item.id().clone();
    let autostart_id = autostart_item.id().clone();
    let settings_id = settings_item.id().clone();
    let about_id = about_item.id().clone();
    let quit_id = quit_item.id().clone();
    menu.append(&capture_item).map_err(|e| e.to_string())?;
    menu.append(&repeat_item).map_err(|e| e.to_string())?;
    menu.append(&window_capture_item)
        .map_err(|e| e.to_string())?;
    menu.append(&delay_3_item).map_err(|e| e.to_string())?;
    menu.append(&delay_5_item).map_err(|e| e.to_string())?;
    menu.append(&delay_10_item).map_err(|e| e.to_string())?;
    if let Some(item) = &voice_item {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    if let Some(item) = &video_item {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    if let Some(item) = &video_pause_item {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    menu.append(&history_item).map_err(|e| e.to_string())?;
    menu.append(&autostart_item).map_err(|e| e.to_string())?;
    menu.append(&settings_item).map_err(|e| e.to_string())?;
    menu.append(&about_item).map_err(|e| e.to_string())?;
    menu.append(&quit_item).map_err(|e| e.to_string())?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_menu_on_left_click(false)
        .with_tooltip("Snipping Tool UL")
        .with_icon(icon)
        .build()
        .map_err(|e| e.to_string())?;

    Ok(TrayState {
        capture_id,
        capture_item,
        repeat_id,
        repeat_item,
        window_capture_id,
        window_capture_item,
        delay_items: [delay_3_item, delay_5_item, delay_10_item],
        history_item,
        settings_item,
        about_item,
        quit_item,
        update_item: None,
        update_version: String::new(),
        capture_hotkey: RefCell::new(None),
        repeat_hotkey: RefCell::new(None),
        voice_id,
        voice_item,
        voice_hotkey: RefCell::new(None),
        voice_recording: std::cell::Cell::new(false),
        video_id,
        video_item,
        video_hotkey: RefCell::new(None),
        video_recording: std::cell::Cell::new(false),
        video_pause_id,
        video_pause_item,
        video_pause_enabled: std::cell::Cell::new(false),
        video_paused: std::cell::Cell::new(false),
        delay_3_id,
        delay_5_id,
        delay_10_id,
        history_id,
        autostart_id,
        autostart_check: autostart_item,
        settings_id,
        about_id,
        quit_id,
        update_id: None,
        menu,
        _tray: tray,
    })
}

impl TrayState {
    /// Adds an "Update available" item at the top of the menu, once.
    pub fn show_update(&mut self, version: &str) -> Result<(), String> {
        if self.update_id.is_some() {
            return Ok(());
        }
        let item = MenuItem::new(update_text(version), true, None);
        self.menu.prepend(&item).map_err(|e| e.to_string())?;
        self.update_id = Some(item.id().clone());
        self.update_item = Some(item);
        self.update_version = version.to_string();
        Ok(())
    }

    pub fn update_repeat_hotkey(&self, hotkey: Option<&str>) {
        *self.repeat_hotkey.borrow_mut() = hotkey.map(str::to_string);
        self.repeat_item.set_text(repeat_text(hotkey));
    }

    pub fn update_capture_hotkey(&self, hotkey: Option<&str>) {
        *self.capture_hotkey.borrow_mut() = hotkey.map(str::to_string);
        let (label, tooltip) = capture_hotkey_text(hotkey);
        self.capture_item.set_text(label);
        if let Err(error) = self._tray.set_tooltip(Some(tooltip)) {
            tracing::warn!("Could not update capture shortcut tooltip: {error}");
        }
    }

    /// Voice note item: its shortcut, and Stop while a note is recording.
    pub fn update_voice(&self, hotkey: Option<&str>, recording: bool) {
        *self.voice_hotkey.borrow_mut() = hotkey.map(str::to_string);
        self.voice_recording.set(recording);
        if let Some(item) = &self.voice_item {
            item.set_text(voice_text(hotkey, recording));
        }
        let tooltip = if recording {
            format!("Snipping Tool UL\n{}", tr("Recording a voice note"))
        } else {
            capture_hotkey_text(self.capture_hotkey.borrow().as_deref()).1
        };
        if let Err(error) = self._tray.set_tooltip(Some(tooltip)) {
            tracing::warn!("Could not update the tray tooltip: {error}");
        }
    }

    /// Screen recording item: its shortcut, and Stop while recording.
    pub fn update_video(&self, hotkey: Option<&str>, recording: bool) {
        *self.video_hotkey.borrow_mut() = hotkey.map(str::to_string);
        self.video_recording.set(recording);
        if let Some(item) = &self.video_item {
            item.set_text(video_text(hotkey, recording));
        }
        let tooltip = if recording {
            format!("Snipping Tool UL\n{}", tr("Recording the screen"))
        } else if self.voice_recording.get() {
            format!("Snipping Tool UL\n{}", tr("Recording a voice note"))
        } else {
            capture_hotkey_text(self.capture_hotkey.borrow().as_deref()).1
        };
        if let Err(error) = self._tray.set_tooltip(Some(tooltip)) {
            tracing::warn!("Could not update the tray tooltip: {error}");
        }
    }
    pub fn update_video_pause(&self, enabled: bool, paused: bool) {
        if enabled == self.video_pause_enabled.get() && paused == self.video_paused.get() {
            return;
        }
        self.video_pause_enabled.set(enabled);
        self.video_paused.set(paused);
        if let Some(item) = &self.video_pause_item {
            item.set_enabled(enabled);
            item.set_text(video_pause_text(paused));
        }
    }

    /// Re-applies every label in the active language.
    pub fn relabel(&self) {
        let capture = self.capture_hotkey.borrow().clone();
        let repeat = self.repeat_hotkey.borrow().clone();
        self.update_capture_hotkey(capture.as_deref());
        self.update_repeat_hotkey(repeat.as_deref());
        let voice = self.voice_hotkey.borrow().clone();
        self.update_voice(voice.as_deref(), self.voice_recording.get());
        let video = self.video_hotkey.borrow().clone();
        self.update_video(video.as_deref(), self.video_recording.get());
        if let Some(item) = &self.video_pause_item {
            item.set_text(video_pause_text(self.video_paused.get()));
        }
        self.window_capture_item.set_text(tr("Capture Window"));
        self.delay_items[0].set_text(tr("Capture in 3s"));
        self.delay_items[1].set_text(tr("Capture in 5s"));
        self.delay_items[2].set_text(tr("Capture in 10s"));
        self.history_item.set_text(tr("History"));
        self.autostart_check.set_text(tr("Start on login"));
        self.settings_item.set_text(tr("Settings"));
        self.about_item.set_text(tr("About"));
        self.quit_item.set_text(tr("Quit"));
        if let Some(item) = &self.update_item {
            item.set_text(update_text(&self.update_version));
        }
    }
}

fn update_text(version: &str) -> String {
    trf("Update available: {version}", &[("version", &version)])
}

fn voice_text(hotkey: Option<&str>, recording: bool) -> String {
    let label = if recording {
        tr("Stop voice note")
    } else {
        tr("Record voice note")
    };
    match hotkey {
        Some(binding) => format!("{label}\t{binding}"),
        None => label.to_string(),
    }
}

fn video_text(hotkey: Option<&str>, recording: bool) -> String {
    let label = if recording {
        tr("Stop screen recording")
    } else {
        tr("Record screen")
    };
    match hotkey {
        Some(binding) => format!("{label}\t{binding}"),
        None => label.to_string(),
    }
}
fn video_pause_text(paused: bool) -> &'static str {
    if paused {
        tr("Resume screen recording")
    } else {
        tr("Pause screen recording")
    }
}

fn repeat_text(hotkey: Option<&str>) -> String {
    match hotkey {
        Some(binding) => format!("{}\t{binding}", tr("Snip same area again")),
        None => tr("Snip same area again").to_string(),
    }
}

fn capture_hotkey_text(hotkey: Option<&str>) -> (String, String) {
    match hotkey {
        Some(binding) => (
            format!("{}\t{binding}", tr("Capture screenshot")),
            format!("Snipping Tool UL\n{}: {binding}", tr("Capture screenshot")),
        ),
        None => (
            tr("Capture screenshot (hotkey unavailable)").to_string(),
            format!(
                "Snipping Tool UL\n{}",
                tr("Capture hotkey unavailable. Use New or Settings.")
            ),
        ),
    }
}

pub fn tray_rgba(light_taskbar: bool) -> &'static [u8; 32 * 32 * 4] {
    if light_taskbar {
        include_bytes!("../assets/ul-tray-on-light.rgba")
    } else {
        include_bytes!("../assets/ul-tray-on-dark.rgba")
    }
}

fn system_taskbar_is_light() -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Registry::*;
        let mut light = 0u32;
        let mut bytes = std::mem::size_of::<u32>() as u32;
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            windows::core::w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut _ as _),
            Some(&mut bytes),
        );
        light == 1
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}
