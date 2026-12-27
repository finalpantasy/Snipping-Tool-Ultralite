use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use tiny_skia::Pixmap;
use winit::window::Window;

use crate::config::Config;
use crate::geometry::{Color, Point};
use crate::i18n::{n_, tr};
use crate::icons::IconCache;
use crate::launcher::{clip_button, fitted};
use crate::theme;
use crate::ui::{measure, Canvas, Rect};

/// Width / height of the settings window in logical pixels.
pub const WIN_W: u32 = 420;
pub const WIN_H: u32 = 660;

/// Same annotation colors used by the editor, with stable saved names.
const COLOR_CHOICES: &[(&str, Color)] = &[
    ("red", Color::red()),
    ("blue", Color::blue()),
    ("green", Color::green()),
    ("yellow", Color::yellow()),
    ("mauve", Color::mauve()),
];

#[cfg(windows)]
const TABS: [&str; 5] = [
    n_("General"),
    n_("Shortcuts"),
    n_("Tools"),
    n_("Windows"),
    n_("Recording"),
];
#[cfg(not(windows))]
const TABS: [&str; 4] = [n_("General"), n_("Shortcuts"), n_("Tools"), n_("Windows")];

// Layout grid, logical pixels. Sections are cards; rows put the label on the
// left and the control flush right, so every control shares one edge.
const LEFT: f32 = 24.;
const CONTENT_W: f32 = WIN_W as f32 - LEFT * 2.;
const CARD_X: f32 = 16.;
const CARD_W: f32 = WIN_W as f32 - CARD_X * 2.;
const ROW_X: f32 = 30.;
const ROW_R: f32 = WIN_W as f32 - 30.;
const ROW_H: f32 = 30.;
const LIST_ROW_H: f32 = 24.;
const LIST_TOP: f32 = 121.;

/// Actions produced by clicking a region.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    SelectColor(usize),
    ThicknessDown,
    ThicknessUp,
    BrowseDir,
    ToggleAutostart,
    ToggleHistory,
    ToggleUpdateCheck,
    ToggleEditorOnTop,
    ToggleVoiceMicrophone,
    ToggleVoicePcSound,
    ToggleVideoMicrophone,
    ToggleVideoPcSound,
    ToggleVoiceHotkey,
    ToggleVideoHotkey,
    VideoFpsPrev,
    VideoFpsNext,
    LanguagePrev,
    LanguageNext,
    ToggleTheme,
    SetCloseBehavior(bool),
    TakeOverWindows,
    RestoreWindows,
    ClickShortcut(usize),
    ClickHotkey,
    ToggleToolbar(usize),
    SaveClose,
    SwitchTab(usize),
}

/// A clickable rectangle mapped to an action.
struct HitRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: Action,
}

pub struct SettingsWindow {
    pub window: Arc<Window>,
    pub surface: crate::native_surface::Surface,
    ui: SettingsUi,
    frame: Option<Pixmap>,
    /// Theme the native caption was last styled for; restyle only on change.
    styled: Option<theme::ThemeMode>,
}
impl std::ops::Deref for SettingsWindow {
    type Target = SettingsUi;
    fn deref(&self) -> &Self::Target {
        &self.ui
    }
}
impl std::ops::DerefMut for SettingsWindow {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.ui
    }
}
pub struct SettingsUi {
    pub config: Config,
    icons: IconCache,
    pub needs_redraw: bool,
    hit_rects: Vec<HitRect>,
    pub cursor_pos: (f32, f32),
    /// Index of the shortcut currently being edited (0-13), or None.
    pub editing_shortcut: Option<usize>,
    /// True while waiting for the user to press the new global-hotkey combo.
    pub editing_hotkey: bool,
    /// True once config.toml was written by this window, even if a later
    /// step (startup registration) failed and kept the window open.
    pub saved: bool,
    /// Active tab index: 0=General, 1=Shortcuts, 2=Tools, 3=Windows.
    pub active_tab: usize,
    pub integration_pending: bool,
    pub integration_status: String,
    pub save_error: Option<String>,
    /// Index of the currently hovered hit rect (for redraw optimization).
    hovered: Option<usize>,
    /// Pending result channel for the async folder-picker dialog.
    browse_rx: Option<Receiver<Option<String>>>,
    /// Auto-start choice made in this window, written only on Save. `None`
    /// until the user toggles it, so Save never undoes a tray change.
    autostart: Option<bool>,
    /// Auto-start state shown since the window opened, read from the registry once.
    autostart_seen: Option<bool>,
}

/// The startup registration Save writes, if any. A choice made in Settings is
/// applied. An untouched switch only rewrites a registration that is still
/// enabled now (its Run value may point at a previous version's folder after
/// an upgrade), so a tray toggle made while Settings was open is kept.
fn autostart_to_apply(
    choice: Option<bool>,
    seen: Option<bool>,
    enabled_now: impl FnOnce() -> bool,
) -> Option<bool> {
    match choice {
        Some(true) => Some(true),
        Some(false) => enabled_now().then_some(false),
        None => (seen == Some(true) && enabled_now()).then_some(true),
    }
}

/// Paints controls and records their logical hit targets in one pass.
struct Painter<'a> {
    c: Canvas<'a>,
    hits: &'a mut Vec<HitRect>,
    cursor: (f32, f32),
}

impl Painter<'_> {
    fn hover(&self, r: Rect) -> bool {
        let (x, y) = self.cursor;
        x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
    }

    fn hit(&mut self, r: Rect, action: Action) {
        self.hits.push(HitRect {
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            action,
        });
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        measure(text, size * self.c.scale) / self.c.scale
    }

    /// Draw text whose cap height is centered on `mid`.
    fn text_mid(&mut self, x: f32, mid: f32, text: &str, size: f32, rgb: (u8, u8, u8)) {
        let top = self.c.cap_centered_top(mid, size);
        self.c.label(x, top, text, size, rgb);
    }

    fn text_right(&mut self, right: f32, mid: f32, text: &str, size: f32, rgb: (u8, u8, u8)) {
        let w = self.width(text, size);
        self.text_mid(right - w, mid, text, size, rgb);
    }

    fn header(&mut self) {
        // The title's caps share the gear's middle line.
        self.c.icon("gear", LEFT, 18., 22., theme::text_normal());
        self.text_mid(LEFT + 32., 29., tr("Settings"), 16., theme::text_normal());
    }

    fn tabs(&mut self, active: usize) {
        let track = Rect::new(LEFT, 50., CONTENT_W, 32.);
        self.c.round(track, 9., theme::bg_2(), 0.7);
        let w = CONTENT_W / TABS.len() as f32;
        for (i, name) in TABS.iter().enumerate() {
            let r = Rect::new(LEFT + i as f32 * w, track.y, w, track.h);
            let pill = Rect::new(r.x + 3., r.y + 3., r.w - 6., r.h - 6.);
            if i == active {
                self.c.round(pill, 7., theme::bg_4(), 1.);
            } else if self.hover(r) {
                self.c.round(pill, 7., theme::bg_3(), 0.8);
            }
            let color = if i == active {
                theme::text_normal()
            } else {
                theme::text_muted()
            };
            let (name, size) = fitted(tr(name), 13., w - 14.);
            self.c.centered_in(r, &name, size, color);
            self.hit(r, Action::SwitchTab(i));
        }
    }

    /// Section title plus its card; returns the top of the first row.
    fn section(&mut self, y: f32, title: &str, rows_h: f32) -> f32 {
        self.c.label(LEFT, y, tr(title), 12., theme::text_muted());
        self.c.round(
            Rect::new(CARD_X, y + 18., CARD_W, rows_h + 6.),
            10.,
            theme::bg_2(),
            0.55,
        );
        y + 21.
    }

    fn divider(&mut self, y: f32) {
        self.c.round(
            Rect::new(ROW_X, y, ROW_R - ROW_X, 1.),
            0.,
            theme::border(),
            0.4,
        );
    }

    /// `control_w` is the width the row's control takes at the right; the
    /// label shrinks to 10.5 px, then ellipsizes, to fit the space left of it.
    fn row(&mut self, top: f32, h: f32, label: &str, control_w: f32) -> Rect {
        let room = ROW_R - ROW_X - control_w - 12.;
        let (label, size) = fitted(tr(label), 13., room);
        self.text_mid(ROW_X, top + h / 2., &label, size, theme::text_normal());
        Rect::new(CARD_X, top, CARD_W, h)
    }

    fn switch(&mut self, row: Rect, on: bool, action: Action) {
        let mid = row.y + row.h / 2.;
        let track = Rect::new(ROW_R - 40., mid - 11., 40., 22.);
        let hovered = self.hover(row);
        if on {
            self.c
                .round(track, 11., theme::accent(), if hovered { 0.85 } else { 1. });
        } else {
            self.c
                .round(track, 11., theme::bg_4(), if hovered { 0.95 } else { 0.6 });
            self.c.outline(track, 11., theme::border_strong(), 1.);
        }
        let k = 14.;
        let kx = if on {
            track.x + track.w - 4. - k
        } else {
            track.x + 4.
        };
        let knob = if on {
            theme::text_on_accent()
        } else {
            theme::text_soft()
        };
        self.c
            .round(Rect::new(kx, mid - k / 2., k, k), k / 2., knob, 1.);
        self.hit(row, action);
    }

    /// Longest a segmented control may grow, so its row label keeps room.
    const SEG_MAX: f32 = 236.;

    /// Font size for a segmented control: 12 px, shrunk to 10.5 to fit.
    fn seg_size(&self, options: &[&str]) -> f32 {
        let text: f32 = options.iter().map(|o| self.width(tr(o), 12.)).sum();
        let chrome = 22. * options.len() as f32 + 4.;
        if text + chrome <= Self::SEG_MAX {
            12.
        } else {
            (12. * (Self::SEG_MAX - chrome) / text).clamp(10.5, 12.)
        }
    }

    /// Width a segmented control will take, for sizing its row label.
    fn seg_width(&self, options: &[&str]) -> f32 {
        let size = self.seg_size(options);
        options
            .iter()
            .map(|o| (self.width(tr(o), size) + 22.).min(Self::SEG_MAX))
            .sum::<f32>()
            + 4.
    }

    /// Right-aligned segmented control; returns each segment's rect.
    fn segmented(&mut self, row: Rect, options: &[&str], selected: usize) -> Vec<Rect> {
        let mid = row.y + row.h / 2.;
        let size = self.seg_size(options);
        let widths: Vec<f32> = options
            .iter()
            .map(|o| self.width(tr(o), size) + 22.)
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + 4.;
        let track = Rect::new(ROW_R - total, mid - 13., total, 26.);
        self.c.round(track, 7., theme::bg_3(), 0.55);
        let mut x = track.x + 2.;
        let mut rects = Vec::with_capacity(options.len());
        for (i, (label, w)) in options.iter().zip(&widths).enumerate() {
            let seg = Rect::new(x, track.y + 2., *w, track.h - 4.);
            let color = if i == selected {
                self.c.round(seg, 5., theme::accent(), 1.);
                theme::text_on_accent()
            } else {
                if self.hover(seg) {
                    self.c.round(seg, 5., theme::bg_4(), 0.8);
                }
                theme::text_normal()
            };
            let (text, text_size) = fitted(tr(label), size, seg.w - 8.);
            self.c.centered_in(seg, &text, text_size, color);
            rects.push(seg);
            x += w;
        }
        rects
    }

    fn small_button(&mut self, r: Rect) {
        let alpha = if self.hover(r) { 0.95 } else { 0.65 };
        self.c.round(r, 6., theme::bg_3(), alpha);
    }

    fn stepper(&mut self, row: Rect, value: &str) {
        self.stepper_with(
            row,
            value,
            44.,
            [Action::ThicknessDown, Action::ThicknessUp],
        );
    }

    /// Minus button, value, plus button; `actions` are [down, up].
    fn stepper_with(&mut self, row: Rect, value: &str, value_w: f32, actions: [Action; 2]) {
        let mid = row.y + row.h / 2.;
        let b = 24.;
        let plus = Rect::new(ROW_R - b, mid - b / 2., b, b);
        let minus = Rect::new(plus.x - value_w - b, plus.y, b, b);
        let ink = theme::text_normal();
        for (r, action) in [(minus, actions[0]), (plus, actions[1])] {
            self.small_button(r);
            let (cx, cy) = (r.x + r.w / 2., r.y + r.h / 2.);
            self.c
                .round(Rect::new(cx - 5., cy - 0.75, 10., 1.5), 0., ink, 1.);
            if matches!(
                action,
                Action::ThicknessUp | Action::LanguageNext | Action::VideoFpsNext
            ) {
                self.c
                    .round(Rect::new(cx - 0.75, cy - 5., 1.5, 10.), 0., ink, 1.);
            }
            self.hit(r, action);
        }
        let (value, size) = fitted(value, 13., value_w - 6.);
        self.c.centered_in(
            Rect::new(minus.x + b, plus.y, value_w, b),
            &value,
            size,
            ink,
        );
    }

    fn swatches(&mut self, row: Rect, selected: &str) {
        let mid = row.y + row.h / 2.;
        let d = 20.;
        let gap = 10.;
        let n = COLOR_CHOICES.len() as f32;
        let mut x = ROW_R - n * d - (n - 1.) * gap;
        for (i, &(name, color)) in COLOR_CHOICES.iter().enumerate() {
            let dot = Rect::new(x, mid - d / 2., d, d);
            let ring = Rect::new(dot.x - 3., dot.y - 3., d + 6., d + 6.);
            if selected == name {
                self.c.outline(ring, ring.w / 2., theme::accent_alt(), 2.);
            } else if self.hover(ring) {
                self.c
                    .outline(ring, ring.w / 2., theme::border_strong(), 1.);
            }
            let rgb = |v: f32| (v * 255.).round() as u8;
            self.c
                .round(dot, d / 2., (rgb(color.r), rgb(color.g), rgb(color.b)), 1.);
            self.hit(ring, Action::SelectColor(i));
            x += d + gap;
        }
    }

    /// Keycap-style chip used for the hotkey and tool shortcuts.
    fn key_chip(&mut self, r: Rect, text: &str, editing: bool, hovered: bool, rgb: (u8, u8, u8)) {
        self.c.round(
            r,
            6.,
            theme::bg_3(),
            if hovered || editing { 0.95 } else { 0.7 },
        );
        if editing {
            self.c.outline(r, 6., theme::accent_alt(), 1.5);
        }
        self.c.centered_in(r, text, 12., rgb);
    }

    fn list_card(&mut self, intro: &str, rows: usize) {
        let (intro, size) = fitted(tr(intro), 12., CONTENT_W);
        self.c.label(LEFT, 96., &intro, size, theme::text_muted());
        self.c.round(
            Rect::new(CARD_X, LIST_TOP - 3., CARD_W, rows as f32 * LIST_ROW_H + 6.),
            10.,
            theme::bg_2(),
            0.55,
        );
    }

    fn list_row(&mut self, i: usize, label: &str) -> Rect {
        let row = Rect::new(CARD_X, LIST_TOP + i as f32 * LIST_ROW_H, CARD_W, LIST_ROW_H);
        if self.hover(row) {
            self.c.round(
                Rect::new(row.x + 4., row.y + 1., row.w - 8., row.h - 2.),
                6.,
                theme::bg_3(),
                0.6,
            );
        }
        let mid = row.y + row.h / 2.;
        if let Some(icon) = crate::overlay::toolbar::BUTTONS.get(i).and_then(|b| b.icon) {
            self.c
                .icon(icon, ROW_X, mid - 8., 16., theme::text_normal());
        }
        let (label, size) = fitted(tr(label), 13., ROW_R - 60. - ROW_X - 28.);
        self.text_mid(ROW_X + 28., mid, &label, size, theme::text_normal());
        row
    }

    fn footer(&mut self) {
        let h = WIN_H as f32;
        self.c.round(
            Rect::new(LEFT, h - 72., CONTENT_W, 1.),
            0.,
            theme::border(),
            0.5,
        );
        let save_w = (measure(tr("Save & Close"), 13.) + 28.).clamp(132., 200.);
        let (note, size) = fitted(
            tr("Esc or close discards changes"),
            11.,
            CONTENT_W - save_w - 14.,
        );
        self.text_mid(LEFT, h - 37., &note, size, theme::text_muted());
        let save = Rect::new(WIN_W as f32 - LEFT - save_w, h - 54., save_w, 34.);
        let hovered = self.hover(save);
        if hovered {
            self.c.outline(
                Rect::new(save.x - 2., save.y - 2., save.w + 4., save.h + 4.),
                9.,
                theme::accent_alt(),
                1.5,
            );
        }
        self.c.button(
            save,
            &clip_button(tr("Save & Close"), save_w, false, false),
            None,
            true,
            hovered,
            true,
        );
        self.hit(save, Action::SaveClose);
    }
}

/// Position in [Automatic, each language] of a saved language setting.
fn language_index(setting: &str) -> usize {
    crate::i18n::LANGUAGES
        .iter()
        .position(|l| l.code == setting)
        .map_or(0, |i| i + 1)
}

/// The setting value at `index` in [Automatic, each language].
fn language_setting(index: usize) -> &'static str {
    match index.checked_sub(1) {
        None => crate::i18n::AUTO,
        Some(i) => crate::i18n::LANGUAGES[i].code,
    }
}

/// What the Language control shows for `index`.
fn language_name(index: usize) -> &'static str {
    match index.checked_sub(1) {
        None => tr("Automatic"),
        Some(i) => crate::i18n::LANGUAGES[i].native,
    }
}

/// Shorten from the left with an ellipsis so the end of a path stays visible.
fn fit_left(text: &str, max_w: f32, size: f32, scale: f32) -> String {
    let px = size * scale;
    if measure(text, px) / scale <= max_w {
        return text.to_string();
    }
    let budget = (max_w - measure("...", px) / scale) * scale;
    let mut used = 0.;
    let mut start = text.len();
    for (i, ch) in text.char_indices().rev() {
        used += crate::ui::font().metrics(ch, px).advance_width;
        if used > budget {
            break;
        }
        start = i;
    }
    format!("...{}", &text[start..])
}

impl SettingsUi {
    pub fn new(mut config: Config) -> Self {
        // A hand-edited 0, 100 or nan would otherwise show raw, step from the
        // wrong place and be saved back; drawing already uses this value.
        config.general.default_thickness = config.clamped_thickness();
        Self {
            config,
            icons: IconCache::new(),
            needs_redraw: true,
            hit_rects: Vec::new(),
            cursor_pos: (0.0, 0.0),
            editing_shortcut: None,
            editing_hotkey: false,
            saved: false,
            hovered: None,
            active_tab: 0,
            integration_pending: false,
            integration_status: String::new(),
            save_error: None,
            browse_rx: None,
            autostart: None,
            autostart_seen: None,
        }
    }

    /// True while a folder-picker dialog is open on a background thread.
    pub fn browse_pending(&self) -> bool {
        self.browse_rx.is_some()
    }

    /// Poll the async folder picker. Returns true when the save directory
    /// was just updated (caller should redraw).
    pub fn poll_browse(&mut self) -> bool {
        let Some(rx) = &self.browse_rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(Some(dir)) => {
                self.config.general.save_directory = dir;
                self.browse_rx = None;
                self.needs_redraw = true;
                true
            }
            Ok(None) => {
                self.browse_rx = None;
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.browse_rx = None;
                false
            }
        }
    }

    /// Full render of the settings UI into the softbuffer surface.
    /// Render directly at physical resolution. Hit targets remain logical.
    pub fn draw(&mut self, pixmap: &mut Pixmap) {
        crate::ui::glass_fill(pixmap);
        let scale = pixmap.width() as f32 / WIN_W as f32;
        let seen = *self
            .autostart_seen
            .get_or_insert_with(crate::autostart::is_enabled);
        let autostart = self.autostart.unwrap_or(seen);
        let mut hits = std::mem::take(&mut self.hit_rects);
        hits.clear();
        let mut p = Painter {
            c: Canvas {
                pixmap,
                scale,
                icons: &mut self.icons,
            },
            hits: &mut hits,
            cursor: self.cursor_pos,
        };
        p.header();
        p.tabs(self.active_tab);
        match self.active_tab {
            0 => render_general_tab(&mut p, &self.config, autostart, self.editing_hotkey),
            1 => render_shortcuts_tab(&mut p, &self.config, self.editing_shortcut),
            2 => render_toolbar_tab(&mut p, &self.config),
            4 => render_recording_tab(&mut p, &self.config),
            _ => {
                crate::windows_integration::draw_cached(
                    p.c.pixmap,
                    self.integration_pending,
                    &self.integration_status,
                    Some(Point::new(self.cursor_pos.0, self.cursor_pos.1)),
                    p.c.icons,
                );
                if !self.integration_pending {
                    p.hit(
                        crate::windows_integration::TAKEOVER_BUTTON,
                        Action::TakeOverWindows,
                    );
                    p.hit(
                        crate::windows_integration::RESTORE_BUTTON,
                        Action::RestoreWindows,
                    );
                }
            }
        }
        p.footer();
        if let Some(error) = &self.save_error {
            let r = Rect::new(LEFT, WIN_H as f32 - 96., WIN_W as f32 - LEFT * 2., 32.);
            p.c.round(r, 6., theme::bg_3(), 1.);
            let (error, size) = fitted(tr(error), 11., r.w - 16.);
            p.c.centered_in(r, &error, size, theme::text_normal());
        }
        self.hit_rects = hits;
        self.needs_redraw = false;
    }

    /// Update cursor position and return whether a redraw is needed.
    pub fn on_logical_cursor_moved(&mut self, x: f32, y: f32) -> bool {
        self.cursor_pos = (x, y);
        // Only redraw when the hovered element actually changes
        let old_hovered = self.hovered;
        self.hovered = self
            .hit_rects
            .iter()
            .position(|hr| x >= hr.x && x <= hr.x + hr.w && y >= hr.y && y <= hr.y + hr.h);
        old_hovered != self.hovered
    }

    /// Hit-test a click and return the action, if any.
    pub fn on_click(&self, x: f32, y: f32) -> Option<Action> {
        for hr in &self.hit_rects {
            if x >= hr.x && x <= hr.x + hr.w && y >= hr.y && y <= hr.y + hr.h {
                return Some(hr.action);
            }
        }
        None
    }

    /// Handle an action, returning true if the window should close.
    pub fn handle_action(&mut self, action: Action) -> bool {
        match action {
            Action::SetCloseBehavior(quit) => {
                self.config.general.quit_on_close = quit;
                self.needs_redraw = true;
                false
            }
            Action::SelectColor(idx) => {
                if let Some(&(name, _)) = COLOR_CHOICES.get(idx) {
                    self.config.general.default_color = name.to_string();
                    self.needs_redraw = true;
                }
                false
            }
            Action::ThicknessDown => {
                self.config.general.default_thickness =
                    (self.config.general.default_thickness - 0.5).max(1.0);
                self.needs_redraw = true;
                false
            }
            Action::ThicknessUp => {
                self.config.general.default_thickness =
                    (self.config.general.default_thickness + 0.5).min(20.0);
                self.needs_redraw = true;
                false
            }
            Action::BrowseDir => {
                // Run the dialog on a background thread so the event loop
                // (tray, hotkey, pinned windows) stays responsive; the result
                // is applied via poll_browse() from about_to_wait.
                if self.browse_rx.is_none() {
                    let (tx, rx) = channel();
                    self.browse_rx = Some(rx);
                    std::thread::spawn(move || {
                        let result = rfd::FileDialog::new()
                            .pick_folder()
                            .map(|p| p.to_string_lossy().to_string());
                        let _ = tx.send(result);
                    });
                }
                false
            }
            Action::ToggleHistory => {
                self.config.general.history_enabled = !self.config.general.history_enabled;
                self.needs_redraw = true;
                false
            }
            Action::ToggleUpdateCheck => {
                self.config.general.check_updates = !self.config.general.check_updates;
                self.needs_redraw = true;
                false
            }
            Action::ToggleVoiceMicrophone => {
                self.config.recording.microphone = !self.config.recording.microphone;
                self.needs_redraw = true;
                false
            }
            Action::ToggleVoicePcSound => {
                self.config.recording.pc_sound = !self.config.recording.pc_sound;
                self.needs_redraw = true;
                false
            }
            Action::ToggleVideoMicrophone => {
                self.config.recording.video_microphone = !self.config.recording.video_microphone;
                self.needs_redraw = true;
                false
            }
            Action::ToggleVideoPcSound => {
                self.config.recording.video_pc_sound = !self.config.recording.video_pc_sound;
                self.needs_redraw = true;
                false
            }
            Action::ToggleVoiceHotkey => {
                let recording = &mut self.config.recording;
                recording.voice_hotkey = if recording.voice_hotkey.is_empty() {
                    crate::config::RecordingConfig::default().voice_hotkey
                } else {
                    String::new()
                };
                self.needs_redraw = true;
                false
            }
            Action::ToggleVideoHotkey => {
                let recording = &mut self.config.recording;
                recording.video_hotkey = if recording.video_hotkey.is_empty() {
                    crate::config::RecordingConfig::default().video_hotkey
                } else {
                    String::new()
                };
                self.needs_redraw = true;
                false
            }
            Action::VideoFpsPrev | Action::VideoFpsNext => {
                self.config.recording.video_fps = if matches!(action, Action::VideoFpsNext) {
                    60
                } else {
                    30
                };
                self.needs_redraw = true;
                false
            }
            Action::ToggleEditorOnTop => {
                self.config.general.editor_on_top = !self.config.general.editor_on_top;
                self.needs_redraw = true;
                false
            }
            Action::LanguagePrev | Action::LanguageNext => {
                let count = crate::i18n::LANGUAGES.len() + 1;
                let current = language_index(&self.config.general.language);
                let next = if matches!(action, Action::LanguageNext) {
                    (current + 1) % count
                } else {
                    (current + count - 1) % count
                };
                self.config.general.language = language_setting(next).to_string();
                crate::i18n::set_language(&self.config.general.language);
                self.needs_redraw = true;
                false
            }
            Action::TakeOverWindows | Action::RestoreWindows => false,
            Action::ToggleTheme => {
                let now_light = !self.config.general.theme.eq_ignore_ascii_case("light");
                self.config.general.theme = if now_light { "light" } else { "dark" }.to_string();
                theme::set_mode(self.config.theme_mode());
                self.needs_redraw = true;
                false
            }
            Action::ClickHotkey => {
                self.editing_hotkey = true;
                self.editing_shortcut = None;
                self.needs_redraw = true;
                false
            }
            Action::ToggleAutostart => {
                // Applied on Save like every other setting, so Esc/close discards it.
                let current = self
                    .autostart
                    .or(self.autostart_seen)
                    .unwrap_or_else(crate::autostart::is_enabled);
                self.autostart = Some(!current);
                self.needs_redraw = true;
                false
            }
            Action::ClickShortcut(idx) => {
                self.editing_shortcut = Some(idx);
                self.editing_hotkey = false;
                self.needs_redraw = true;
                false
            }
            Action::ToggleToolbar(idx) => {
                self.config.toolbar.toggle_by_index(idx);
                self.needs_redraw = true;
                false
            }
            Action::SaveClose => {
                self.save_error = None;
                if let Err(e) = self.config.save() {
                    tracing::error!("Failed to save config: {e}");
                    self.save_error =
                        Some(n_("Could not save settings. Check folder access and retry.").into());
                    self.needs_redraw = true;
                    return false;
                }
                self.saved = true;
                // Always rewrite when enabling: the Run value may still point
                // at a previous version's folder after an upgrade.
                if let Some(want) = autostart_to_apply(
                    self.autostart,
                    self.autostart_seen,
                    crate::autostart::is_enabled,
                ) {
                    if let Err(e) = crate::autostart::set_enabled(want) {
                        tracing::error!("Auto-start toggle failed: {e}");
                        self.save_error =
                            Some(n_("Settings saved; startup change failed. Please retry.").into());
                        self.needs_redraw = true;
                        return false;
                    }
                }
                true
            }
            Action::SwitchTab(idx) => {
                self.active_tab = idx;
                self.editing_shortcut = None;
                self.editing_hotkey = false;
                self.needs_redraw = true;
                false
            }
        }
    }

    /// Handle a key press while a shortcut is being edited.
    /// Returns `true` if the key was consumed (a shortcut was being edited).
    pub fn on_key_press(&mut self, key: &str) -> bool {
        if let Some(idx) = self.editing_shortcut {
            if !key.is_empty() {
                self.config.shortcuts.assign(idx, key.to_string());
            }
            self.editing_shortcut = None;
            self.needs_redraw = true;
            true
        } else {
            false
        }
    }
}

fn render_general_tab(p: &mut Painter, config: &Config, autostart: bool, editing_hotkey: bool) {
    let general = &config.general;

    // Annotation defaults
    let top = p.section(96., n_("Annotation"), ROW_H * 2.);
    let row = p.row(top, ROW_H, n_("Default color"), 150.);
    p.swatches(row, &general.default_color);
    p.divider(top + ROW_H);
    let row = p.row(top + ROW_H, ROW_H, n_("Line thickness"), 100.);
    p.stepper(row, &format!("{:.1}", general.default_thickness));

    // Capture and output
    let folder_h = 44.;
    let top = p.section(188., n_("Capture"), ROW_H * 2. + folder_h);
    let hotkey = if editing_hotkey {
        tr("Press keys...")
    } else {
        config.hotkey.capture.as_str()
    };
    let chip_w = (p.width(hotkey, 12.) + 24.).max(110.);
    let row = p.row(top, ROW_H, n_("Capture hotkey"), chip_w);
    let mid = row.y + row.h / 2.;
    let hovered = p.hover(row);
    p.key_chip(
        Rect::new(ROW_R - chip_w, mid - 12., chip_w, 24.),
        hotkey,
        editing_hotkey,
        hovered,
        theme::text_normal(),
    );
    p.hit(row, Action::ClickHotkey);
    p.divider(top + ROW_H);

    let ftop = top + ROW_H;
    p.text_mid(
        ROW_X,
        ftop + 13.,
        tr("Save folder"),
        13.,
        theme::text_normal(),
    );
    let change_w = (measure(tr("Change"), 13.) + 22.).clamp(76., 130.);
    let change = Rect::new(ROW_R - change_w, ftop + folder_h / 2. - 14., change_w, 28.);
    let dir = if general.save_directory.is_empty() {
        "Pictures\\Snipping Tool UL"
    } else {
        general.save_directory.as_str()
    };
    let dir = fit_left(dir, change.x - 12. - ROW_X, 11.5, p.c.scale);
    p.text_mid(ROW_X, ftop + 31., &dir, 11.5, theme::text_muted());
    let folder_row = Rect::new(CARD_X, ftop, CARD_W, folder_h);
    let hovered = p.hover(folder_row);
    p.c.button(
        change,
        &clip_button(tr("Change"), change.w, false, false),
        None,
        false,
        hovered,
        true,
    );
    p.hit(folder_row, Action::BrowseDir);
    p.divider(ftop + folder_h);

    let row = p.row(ftop + folder_h, ROW_H, n_("Uploads"), 190.);
    let room = ROW_R - ROW_X - p.width(tr("Uploads"), 13.) - 16.;
    let (uploads, size) = fitted(tr("No setup · Options > Image host"), 12., room);
    p.text_right(
        ROW_R,
        row.y + row.h / 2.,
        &uploads,
        size,
        theme::text_muted(),
    );

    // App behavior
    let top = p.section(324., n_("App"), ROW_H * 7.);
    let theme_options = [n_("Dark"), n_("Light")];
    let row = p.row(top, ROW_H, n_("Theme"), p.seg_width(&theme_options));
    let light = general.theme.eq_ignore_ascii_case("light");
    let segs = p.segmented(row, &theme_options, usize::from(light));
    // Only the unselected segment flips the theme.
    p.hit(segs[usize::from(!light)], Action::ToggleTheme);
    p.divider(top + ROW_H);
    let row = p.row(top + ROW_H, ROW_H, n_("Keep capture history"), 40.);
    p.switch(row, general.history_enabled, Action::ToggleHistory);
    p.divider(top + ROW_H * 2.);
    let row = p.row(top + ROW_H * 2., ROW_H, n_("Start with Windows"), 40.);
    p.switch(row, autostart, Action::ToggleAutostart);
    p.divider(top + ROW_H * 3.);
    let close_options = [n_("Keep in tray"), n_("Quit completely")];
    let row = p.row(
        top + ROW_H * 3.,
        ROW_H,
        n_("When closed"),
        p.seg_width(&close_options),
    );
    let segs = p.segmented(row, &close_options, usize::from(general.quit_on_close));
    p.hit(segs[0], Action::SetCloseBehavior(false));
    p.hit(segs[1], Action::SetCloseBehavior(true));
    p.divider(top + ROW_H * 4.);
    // One request to GitHub a week at most; never downloads anything.
    let row = p.row(top + ROW_H * 4., ROW_H, n_("Check for updates weekly"), 40.);
    p.switch(row, general.check_updates, Action::ToggleUpdateCheck);
    p.divider(top + ROW_H * 5.);
    let row = p.row(
        top + ROW_H * 5.,
        ROW_H,
        n_("Keep editor on top after a snip"),
        40.,
    );
    p.switch(row, general.editor_on_top, Action::ToggleEditorOnTop);
    p.divider(top + ROW_H * 6.);
    let row = p.row(top + ROW_H * 6., ROW_H, n_("Language"), 172.);
    let language = language_index(&general.language);
    p.stepper_with(
        row,
        language_name(language),
        122.,
        [Action::LanguagePrev, Action::LanguageNext],
    );
}

/// Independent controls for voice notes and screen recording.
fn render_recording_tab(p: &mut Painter, config: &Config) {
    let recording = &config.recording;
    let top = p.section(105., n_("Voice note"), ROW_H * 3.);
    let row = p.row(top, ROW_H, n_("Voice note microphone"), 40.);
    p.switch(row, recording.microphone, Action::ToggleVoiceMicrophone);
    p.divider(top + ROW_H);
    let row = p.row(top + ROW_H, ROW_H, n_("Voice note PC sound"), 40.);
    p.switch(row, recording.pc_sound, Action::ToggleVoicePcSound);
    p.divider(top + ROW_H * 2.);
    let voice_on = !recording.voice_hotkey.is_empty();
    let row = p.row(top + ROW_H * 2., ROW_H, n_("Voice note shortcut"), 152.);
    p.switch(row, voice_on, Action::ToggleVoiceHotkey);
    let voice_binding = if voice_on {
        recording.voice_hotkey.clone()
    } else {
        crate::config::RecordingConfig::default().voice_hotkey
    };
    p.text_right(
        ROW_R - 52.,
        row.y + row.h / 2.,
        &voice_binding,
        12.,
        if voice_on {
            theme::text_normal()
        } else {
            theme::text_muted()
        },
    );
    let top = p.section(240., n_("Screen recording"), ROW_H * 4.);
    let row = p.row(top, ROW_H, n_("Screen recording microphone"), 40.);
    p.switch(
        row,
        recording.video_microphone,
        Action::ToggleVideoMicrophone,
    );
    p.divider(top + ROW_H);
    let row = p.row(top + ROW_H, ROW_H, n_("Screen recording PC sound"), 40.);
    p.switch(row, recording.video_pc_sound, Action::ToggleVideoPcSound);
    p.divider(top + ROW_H * 2.);
    let fps_row = p.row(top + ROW_H * 2., ROW_H, n_("Screen recording FPS"), 88.);
    p.stepper_with(
        fps_row,
        &format!("{} FPS", recording.video_fps),
        88.,
        [Action::VideoFpsPrev, Action::VideoFpsNext],
    );
    p.divider(top + ROW_H * 3.);
    let video_on = !recording.video_hotkey.is_empty();
    let row = p.row(
        top + ROW_H * 3.,
        ROW_H,
        n_("Screen recording shortcut"),
        152.,
    );
    p.switch(row, video_on, Action::ToggleVideoHotkey);
    let video_binding = if video_on {
        recording.video_hotkey.clone()
    } else {
        crate::config::RecordingConfig::default().video_hotkey
    };
    p.text_right(
        ROW_R - 52.,
        row.y + row.h / 2.,
        &video_binding,
        12.,
        if video_on {
            theme::text_normal()
        } else {
            theme::text_muted()
        },
    );
}

fn render_shortcuts_tab(p: &mut Painter, config: &Config, editing: Option<usize>) {
    let entries = config.shortcuts.entries();
    p.list_card(
        n_("Click a tool, then press a letter. Esc cancels."),
        entries.len(),
    );
    // Keys bound to more than one tool are rendered in red.
    let is_duplicate = |key: &str| -> bool {
        !key.is_empty()
            && entries
                .iter()
                .filter(|(_, _, k)| k.eq_ignore_ascii_case(key))
                .count()
                > 1
    };
    for (i, (_, label, key)) in entries.iter().enumerate() {
        let row = p.list_row(i, label);
        let active = editing == Some(i);
        let mid = row.y + row.h / 2.;
        let chip = Rect::new(ROW_R - 44., mid - 10., 44., 20.);
        let text = if active {
            "...".to_string()
        } else {
            key.to_uppercase()
        };
        let rgb = if !active && is_duplicate(key) {
            theme::red()
        } else {
            theme::text_normal()
        };
        let hovered = p.hover(row);
        p.key_chip(chip, &text, active, hovered, rgb);
        p.hit(row, Action::ClickShortcut(i));
    }
}

fn render_toolbar_tab(p: &mut Painter, config: &Config) {
    let entries = config.toolbar.entries();
    p.list_card("Choose which tools appear in the editor.", entries.len());
    for (i, (_, label, enabled)) in entries.iter().enumerate() {
        let row = p.list_row(i, label);
        let mid = row.y + row.h / 2.;
        let bx = Rect::new(ROW_R - 18., mid - 9., 18., 18.);
        if *enabled {
            p.c.round(bx, 5., theme::accent(), 1.);
            p.c.icon("check", bx.x + 3., bx.y + 3., 12., theme::text_on_accent());
        } else {
            p.c.round(bx, 5., theme::bg_4(), 0.5);
            p.c.outline(bx, 5., theme::border_strong(), 1.);
        }
        p.hit(row, Action::ToggleToolbar(i));
    }
}

impl SettingsWindow {
    pub fn new(
        window: Arc<Window>,
        surface: crate::native_surface::Surface,
        config: Config,
    ) -> Self {
        Self {
            window,
            surface,
            ui: SettingsUi::new(config),
            frame: None,
            // The caller and Surface::new have already styled the caption.
            styled: Some(theme::mode()),
        }
    }
    pub fn on_cursor_moved(&mut self, x: f32, y: f32) -> bool {
        let dpi = self.window.scale_factor() as f32;
        self.ui.on_logical_cursor_moved(x / dpi, y / dpi)
    }
    pub fn render(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if self.frame.as_ref().map_or(true, |p| {
            (p.width(), p.height()) != (size.width, size.height)
        }) {
            self.frame = Pixmap::new(size.width, size.height);
        }
        let Some(frame) = &mut self.frame else {
            return;
        };
        self.ui.draw(frame);
        // DWM caption calls are only needed when the theme changes, not per hover.
        let mode = theme::mode();
        if self.styled != Some(mode) {
            crate::launcher::style_window(&self.window);
            self.styled = Some(mode);
        }
        // draw starts with a full glass_fill, so the frame is swizzled in
        // place instead of kept as a second full-size BGRA copy.
        let _ = self.surface.present_consumed(frame);
    }
}

#[cfg(test)]
mod autostart_tests {
    use super::*;

    #[test]
    fn untouched_switch_never_undoes_a_tray_change() {
        // Shown off, then enabled from the tray: Save keeps it enabled.
        assert_eq!(autostart_to_apply(None, Some(false), || true), None);
        // Shown on, then removed from the tray: Save does not re-enable it.
        assert_eq!(autostart_to_apply(None, Some(true), || false), None);
        // Still enabled: Save refreshes the Run value for this version.
        assert_eq!(autostart_to_apply(None, Some(true), || true), Some(true));
        assert_eq!(autostart_to_apply(None, None, || true), None);
    }

    #[test]
    fn a_choice_made_in_settings_is_applied_on_save() {
        assert_eq!(
            autostart_to_apply(Some(true), Some(false), || false),
            Some(true)
        );
        assert_eq!(
            autostart_to_apply(Some(false), Some(true), || true),
            Some(false)
        );
        assert_eq!(autostart_to_apply(Some(false), Some(true), || false), None);
    }

    #[test]
    fn fps_controls_are_directional() {
        let mut ui = SettingsUi::new(Config::default());
        ui.handle_action(Action::VideoFpsNext);
        ui.handle_action(Action::VideoFpsNext);
        assert_eq!(ui.config.recording.video_fps, 60);
        ui.handle_action(Action::VideoFpsPrev);
        ui.handle_action(Action::VideoFpsPrev);
        assert_eq!(ui.config.recording.video_fps, 30);
    }

    #[test]
    fn drawing_settings_does_not_record_a_startup_choice() {
        let mut ui = SettingsUi::new(Config::default());
        let mut pixmap = Pixmap::new(WIN_W, WIN_H).unwrap();
        ui.draw(&mut pixmap);
        assert!(ui.autostart.is_none());
        assert!(ui.autostart_seen.is_some());
        let seen = ui.autostart_seen.unwrap();
        ui.handle_action(Action::ToggleAutostart);
        assert_eq!(ui.autostart, Some(!seen));
    }
}
