//! Compact native capture window and shared dropdown model.
use crate::i18n::{tr, trf};
use crate::{
    config::WorkflowConfig,
    geometry::Point,
    icons::IconCache,
    ui::{self, Canvas, Rect},
};
use std::{cell::RefCell, sync::Arc};
use tiny_skia::Pixmap;
use winit::{
    event_loop::ActiveEventLoop,
    window::{Window, WindowAttributes},
};
pub const WIDTH: u32 = 660;
pub const HEIGHT: u32 = 372;
pub const COMPACT_HEIGHT: u32 = 112;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureMode {
    #[default]
    Region,
    Window,
    FullScreen,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    SizeDown,
    SizeUp,
    SetSize(u16),
    EditSize,
    DeleteAnnotation,
    New,
    Mode(CaptureMode),
    Delay,
    SetDelay(u32),
    Preview,
    AutoSave,
    ConfirmUpload,
    Settings,
    Quit,
    History,
    Record,
    Upload,
    DismissUploadFeedback,
    UploadFeedbackBody,
    ConfirmPublicUpload,
    CancelUpload,
    Connect,
    SetHost(crate::upload::UploadHost),
    SaveConnection,
    CancelConnection,
    ToggleModes,
    ToggleDelay,
    ToggleOptions,
    Dismiss,
    Button(usize),
    Undo,
    Redo,
    ResetZoom,
    ToggleTools,
    ToggleColors,
    CustomColor,
    OpenUpdate,
    /// Drag the image into another app as a PNG file.
    DragOut,
    /// Pixelate emails, long numbers and keys found by OCR.
    Redact,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Menu {
    Annotation,
    #[default]
    None,
    Modes,
    Delay,
    Options,
    UploadConfirm,
    Hosts,
    Tools,
    Colors,
}
#[derive(Clone, Copy)]
pub struct Target {
    pub rect: Rect,
    pub action: Action,
}
impl Target {
    pub fn new(x: f32, y: f32, w: f32, h: f32, action: Action) -> Self {
        Self {
            rect: Rect::new(x, y, w, h),
            action,
        }
    }
}
/// Shrinks `text` from `size` toward 10.5 px to fit `width`, then ellipsizes.
pub fn fitted(text: &str, size: f32, width: f32) -> (String, f32) {
    let natural = ui::measure(text, size);
    if natural <= width {
        return (text.to_string(), size);
    }
    let size = (size * width / natural).max(10.5).min(size);
    if ui::measure(text, size) <= width {
        return (text.to_string(), size);
    }
    let mut out: String = text.to_string();
    while !out.is_empty() && ui::measure(&format!("{out}…"), size) > width {
        out.pop();
    }
    (format!("{}…", out.trim_end()), size)
}

/// Ellipsizes a button label that would overflow a `width`-wide button.
pub(crate) fn clip_button(text: &str, width: f32, icon: bool, chevron: bool) -> String {
    let room = width - 16. - if icon { 24. } else { 0. } - if chevron { 12. } else { 0. };
    if ui::measure(text, 13.) <= room {
        return text.to_string();
    }
    let mut out = text.to_string();
    while !out.is_empty() && ui::measure(&format!("{out}…"), 13.) > room {
        out.pop();
    }
    format!("{}…", out.trim_end())
}

pub struct Model {
    pub mode: CaptureMode,
    pub delay: u32,
    pub workflow: WorkflowConfig,
    pub history_enabled: bool,
    pub has_image: bool,
    pub connected: bool,
    pub connecting: bool,
    pub draft: String,
    pub status: String,
    pub upload_feedback: crate::upload_feedback::UploadFeedback,
    pub hotkey: String,
    pub menu: Menu,
    pub hovered: Option<Action>,
    pub keyboard_focus: bool,
    pub icons: RefCell<IconCache>,
    /// Version of a newer release found by the weekly check.
    pub update: Option<String>,
    /// The clipboard still holds this editor's image exactly as shown.
    pub copied: bool,
    /// Shortcut that snips the previous area again, when registered.
    pub repeat_hotkey: Option<String>,
    /// True while a screen recording is active or finalizing.
    pub video_recording: bool,
    /// Copy finished just now: the button flashes until this moment.
    pub flash_until: Option<std::time::Instant>,
}
impl Model {
    pub fn new(workflow: WorkflowConfig, hotkey: String) -> Self {
        Self {
            mode: CaptureMode::Region,
            delay: 0,
            workflow,
            history_enabled: false,
            has_image: false,
            connected: false,
            connecting: false,
            draft: String::new(),
            status: String::new(),
            upload_feedback: Default::default(),
            hotkey,
            menu: Menu::None,
            hovered: None,
            keyboard_focus: false,
            icons: RefCell::new(IconCache::new()),
            update: None,
            copied: false,
            repeat_hotkey: None,
            video_recording: false,
            flash_until: None,
        }
    }
    /// The empty launcher is a command strip, not an unused image canvas.
    /// Expand for menus so every existing row remains reachable.
    pub fn height(&self) -> u32 {
        if self.connecting || self.menu != Menu::None {
            HEIGHT
        } else if self.upload_feedback.visible() {
            190
        } else {
            COMPACT_HEIGHT
        }
    }
    pub fn feedback_visible(&self) -> bool {
        self.upload_feedback.visible() && self.menu == Menu::None && !self.connecting
    }
    pub fn escape_dismisses_feedback(&self) -> bool {
        self.feedback_visible() && !self.upload_feedback.busy()
    }
    /// The Home "Update available" link and its click target, shown in place
    /// of the idle hint when the weekly check found a newer release.
    pub fn update_link(&self) -> Option<(Rect, String)> {
        let version = self.update.as_ref()?;
        if !self.status.is_empty()
            || self.menu != Menu::None
            || self.connecting
            || self.upload_feedback.visible()
        {
            return None;
        }
        let text = trf("Update available: {version}", &[("version", version)]);
        let width = ui::measure(&text, 11.);
        Some((Rect::new(638. - width - 4., 74., width + 8., 22.), text))
    }
    pub fn feedback_rect(&self, w: f32, editor: bool) -> Rect {
        Rect::new(w - if editor { 355. } else { 441. }, 68., 320., 110.)
    }
    pub fn feedback_targets(&self, w: f32, editor: bool) -> Vec<Target> {
        if !self.feedback_visible() {
            return Vec::new();
        }
        let r = self.feedback_rect(w, editor);
        let mut targets = Vec::new();
        if !self.upload_feedback.busy() {
            targets.push(Target::new(
                r.x + r.w - 29.,
                r.y + 11.,
                24.,
                24.,
                Action::DismissUploadFeedback,
            ));
        }
        targets.push(Target::new(r.x, r.y, r.w, r.h, Action::UploadFeedbackBody));
        targets
    }
    pub fn render_upload_feedback(&self, c: &mut Canvas, w: f32, editor: bool) {
        if !self.feedback_visible() {
            return;
        }
        let r = self.feedback_rect(w, editor);
        c.round(r, 10., ui::panel(), 1.);
        c.outline(r, 10., ui::focus_color(), 1.);
        // Heading caps and the close glyph share one middle line, which is
        // also the centre of the close target.
        let middle = r.y + 23.;
        let top = c.cap_centered_top(middle, 14.);
        c.label(
            r.x + 14.,
            top,
            self.upload_feedback.heading(),
            14.,
            ui::ink(),
        );
        if !self.upload_feedback.busy() {
            c.icon("close", r.x + r.w - 24., middle - 7., 14., ui::muted());
        }
        let scale = c.scale;
        let fit = |text: &str| {
            let mut value: String = text.chars().take(160).collect();
            let mut clipped = text.chars().count() > 160;
            while ui::measure(&value, 12. * scale) / scale > r.w - 42. {
                value.pop();
                clipped = true;
            }
            if clipped {
                value.push('…');
            }
            value
        };
        c.label(
            r.x + 14.,
            r.y + 43.,
            &fit(self.upload_feedback.detail()),
            12.,
            ui::ink(),
        );
        c.label(
            r.x + 14.,
            r.y + 76.,
            &fit(self.upload_feedback.hint()),
            12.,
            ui::muted(),
        );
    }
    /// The editor's Copy, Save and Upload buttons, right-aligned beside the
    /// gear and as wide as their translated labels.
    fn editor_right(&self, w: f32) -> [Rect; 3] {
        let fit = |texts: &[&str], min: f32| {
            let text = texts.iter().map(|t| ui::measure(t, 13.)).fold(0., f32::max);
            (text + 16. + 24. + 4.).clamp(min, 170.)
        };
        let upload_w = fit(&[tr("Upload"), self.upload_feedback.button_label()], 96.);
        let save_w = fit(&[tr("Save")], 80.);
        let copy_w = fit(&[tr("Copy"), tr("Copied")], 82.);
        let upload = Rect::new(w - 35. - upload_w, 15., upload_w, 32.);
        let save = Rect::new(upload.x - 8. - save_w, 15., save_w, 32.);
        let copy = Rect::new(save.x - 8. - copy_w, 15., copy_w, 32.);
        [copy, save, upload]
    }
    /// The home window's Options button, right-aligned and as wide as its label.
    fn home_options(w: f32) -> Rect {
        let width = (ui::measure(tr("Options"), 13.) + 16. + 24. + 4.).clamp(95., 150.);
        Rect::new(w - 18. - width, 15., width, 32.)
    }
    /// New, capture mode and delay, sized to their translated labels. They keep
    /// the English widths as a minimum and shrink together only when the
    /// buttons on the right leave too little room.
    fn left_bar(&self, w: f32, editor: bool) -> [Rect; 3] {
        let natural = |texts: &[&str], chevron: bool| {
            let text = texts.iter().map(|t| ui::measure(t, 13.)).fold(0., f32::max);
            text + 16. + 24. + if chevron { 12. } else { 0. } + 4.
        };
        let seconds = trf("{seconds} s", &[("seconds", &10)]);
        let wanted = [
            natural(&[tr("New")], false).max(84.),
            natural(&[tr("Rectangle"), tr("Window"), tr("Full screen")], true).max(128.),
            natural(&[tr("Delay"), &seconds], true).max(95.),
        ];
        let right = if editor {
            self.editor_right(w)[0].x
        } else if self.has_image {
            Self::home_options(w).x - 104.
        } else {
            Self::home_options(w).x
        };
        let (start, gap) = (18., 10.);
        let room = (right - 12. - start - gap * 2.).max(150.);
        let total: f32 = wanted.iter().sum();
        let scale = if total > room { room / total } else { 1. };
        let mut x = start;
        wanted.map(|want| {
            let r = Rect::new(x, 15., (want * scale).floor(), 32.);
            x += r.w + gap;
            r
        })
    }
    pub fn bar_targets(&self, w: f32, editor: bool) -> Vec<Target> {
        let [new, modes, delay] = self.left_bar(w, editor);
        let mut t = vec![
            Target::new(new.x, new.y, new.w, new.h, Action::New),
            Target::new(modes.x, modes.y, modes.w, modes.h, Action::ToggleModes),
            Target::new(delay.x, delay.y, delay.w, delay.h, Action::ToggleDelay),
        ];
        if editor {
            let [copy, save, upload] = self.editor_right(w);
            t.extend([
                Target::new(copy.x, copy.y, copy.w, copy.h, Action::Button(22)),
                Target::new(save.x, save.y, save.w, save.h, Action::Button(23)),
                Target::new(upload.x, upload.y, upload.w, upload.h, Action::Upload),
                Target::new(w - 33., 15., 28., 32., Action::ToggleOptions),
            ]);
        } else {
            if self.has_image {
                t.push(Target::new(w - 153., 15., 96., 32., Action::Upload));
            }
            let o = Self::home_options(w);
            t.push(Target::new(o.x, o.y, o.w, o.h, Action::ToggleOptions));
            if let Some(upload) = t.iter_mut().find(|t| t.action == Action::Upload) {
                upload.rect.x = Self::home_options(w).x - 104.;
            }
        }
        t
    }
    pub fn menu_targets(&self, w: f32) -> Vec<Target> {
        match self.menu {
            Menu::Hosts => crate::upload::UploadHost::ALL
                .iter()
                .enumerate()
                .map(|(i, host)| {
                    Target::new(
                        w - 350.,
                        82. + i as f32 * 40.,
                        332.,
                        40.,
                        Action::SetHost(*host),
                    )
                })
                .collect(),
            Menu::Modes => [
                CaptureMode::Region,
                CaptureMode::Window,
                CaptureMode::FullScreen,
            ]
            .iter()
            .enumerate()
            .map(|(i, m)| Target::new(114., 55. + i as f32 * 32., 178., 32., Action::Mode(*m)))
            .collect(),
            Menu::Delay => [0, 3, 5, 10]
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    Target::new(250., 55. + i as f32 * 32., 152., 32., Action::SetDelay(*s))
                })
                .collect(),
            Menu::UploadConfirm => vec![
                Target::new((w - 360.) / 2. + 18., 194., 96., 32., Action::CancelUpload),
                Target::new(
                    (w - 360.) / 2. + 160.,
                    194.,
                    182.,
                    32.,
                    Action::ConfirmPublicUpload,
                ),
            ],
            Menu::Options => [
                Action::History,
                Action::Preview,
                Action::AutoSave,
                Action::ConfirmUpload,
                Action::Connect,
                #[cfg(windows)]
                Action::Record,
                Action::Settings,
                Action::Quit,
            ]
            .into_iter()
            .enumerate()
            .map(|(i, action)| {
                let section_gap = if i < 3 {
                    0.
                } else if i < 5 {
                    21.
                } else {
                    42.
                };
                Target::new(
                    w - 350.,
                    76. + i as f32 * 30. + section_gap,
                    332.,
                    28.,
                    action,
                )
            })
            .collect(),
            _ => Vec::new(),
        }
    }
    fn targets(&self) -> Vec<Target> {
        if self.connecting {
            return vec![
                Target::new(104., 236., 146., 32., Action::SaveConnection),
                Target::new(260., 236., 86., 32., Action::CancelConnection),
            ];
        }
        if self.menu != Menu::None {
            self.menu_targets(WIDTH as f32)
        } else {
            let mut targets = self.feedback_targets(WIDTH as f32, false);
            targets.extend(self.bar_targets(WIDTH as f32, false));
            if let Some(r) = self.update_link() {
                targets.push(Target {
                    rect: r.0,
                    action: Action::OpenUpdate,
                });
            }
            targets
        }
    }
    pub fn hit(&self, p: Point) -> Option<Action> {
        self.targets()
            .into_iter()
            .find(|t| t.rect.contains(p))
            .map(|t| t.action)
            .or_else(|| (self.menu != Menu::None).then_some(Action::Dismiss))
    }
    pub fn hover(&mut self, p: Point) -> bool {
        let was_focused = self.keyboard_focus;
        self.keyboard_focus = false;
        let h = self.hit(p).filter(|a| *a != Action::Dismiss);
        let changed = was_focused || h != self.hovered;
        self.hovered = h;
        changed
    }
    pub fn navigate(&mut self, direction: i32, w: f32) {
        let targets = if self.menu == Menu::None {
            self.bar_targets(w, false)
        } else {
            self.menu_targets(w)
        };
        step_focus(self, &targets, direction);
    }
    pub fn enter(&self, w: f32) -> Option<Action> {
        if self.menu != Menu::None {
            self.hovered
                .filter(|a| self.menu_targets(w).iter().any(|t| t.action == *a))
                .or_else(|| self.menu_targets(w).first().map(|t| t.action))
        } else if self.keyboard_focus {
            self.hovered
        } else {
            Some(Action::New)
        }
    }
    pub fn activate(&mut self, a: Action) -> bool {
        let next = match a {
            Action::Preview | Action::AutoSave | Action::ConfirmUpload => return false,
            Action::ToggleModes => Menu::Modes,
            Action::ToggleDelay => Menu::Delay,
            Action::ToggleOptions => Menu::Options,
            Action::Connect => Menu::Hosts,
            Action::SetHost(host) => {
                self.workflow.upload_host = host;
                self.menu = Menu::Options;
                return false;
            }
            Action::Dismiss => Menu::None,
            _ => {
                self.menu = Menu::None;
                return false;
            }
        };
        self.menu = if self.menu == next { Menu::None } else { next };
        true
    }
    pub fn cycle_delay(&mut self) {
        self.delay = match self.delay {
            0 => 3,
            3 => 5,
            5 => 10,
            _ => 0,
        };
    }
    pub fn append(&mut self, text: &str) {
        for c in text.chars().filter(|c| c.is_ascii_alphanumeric()) {
            if self.draft.len() < 128 {
                self.draft.push(c);
            }
        }
    }
    pub fn render_bar(&self, c: &mut Canvas, w: f32, editor: bool) {
        // Match the native caption exactly; frost remains in the workspace below.
        c.round(Rect::new(0., 0., w, 62.), 0., ui::base(), 1.0);
        c.round(Rect::new(0., 61., w, 1.), 0., ui::muted(), 0.10);
        let h = |a| self.hovered == Some(a);
        let [new, modes, delay] = self.left_bar(w, editor);
        c.button(
            new,
            &clip_button(tr("New"), new.w, true, false),
            Some("plus"),
            true,
            h(Action::New),
            true,
        );
        let name = match self.mode {
            CaptureMode::Region => tr("Rectangle"),
            CaptureMode::Window => tr("Window"),
            CaptureMode::FullScreen => tr("Full screen"),
        };
        c.dropdown(
            modes,
            &clip_button(name, modes.w, true, true),
            match self.mode {
                CaptureMode::Region => "crop",
                CaptureMode::Window => "window",
                CaptureMode::FullScreen => "screen",
            },
            h(Action::ToggleModes),
        );
        c.dropdown(
            delay,
            &clip_button(
                &if self.delay == 0 {
                    tr("Delay").to_string()
                } else {
                    trf("{seconds} s", &[("seconds", &self.delay)])
                },
                delay.w,
                true,
                true,
            ),
            "clock",
            h(Action::ToggleDelay),
        );
        if editor {
            // Copy stands out while the clipboard lacks the image as shown,
            // and flashes briefly when a copy lands.
            let flash = self
                .flash_until
                .is_some_and(|t| t > std::time::Instant::now());
            let [copy, save, upload] = self.editor_right(w);
            c.button(
                copy,
                &clip_button(
                    if self.copied {
                        tr("Copied")
                    } else {
                        tr("Copy")
                    },
                    copy.w,
                    true,
                    false,
                ),
                Some(if self.copied { "check" } else { "copy" }),
                !self.copied || flash,
                h(Action::Button(22)),
                true,
            );
            c.button(
                save,
                &clip_button(tr("Save"), save.w, true, false),
                Some("save"),
                false,
                h(Action::Button(23)),
                true,
            );
            c.button(
                upload,
                &clip_button(
                    self.upload_feedback.button_label(),
                    upload.w,
                    !self.upload_feedback.visible(),
                    false,
                ),
                if self.upload_feedback.visible() {
                    None
                } else {
                    Some("upload")
                },
                self.upload_feedback.visible(),
                h(Action::Upload),
                true,
            );
            if h(Action::ToggleOptions) {
                c.round(Rect::new(w - 33., 15., 28., 32.), 6., (255, 255, 255), 0.09);
            }
            // Centre the gear on its 28-pixel target.
            c.icon("gear", w - 28., 22., 18., ui::muted());
        } else {
            // Before the first snip there is nothing to upload.
            if self.has_image {
                c.button(
                    Rect::new(Self::home_options(w).x - 104., 15., 96., 32.),
                    &clip_button(
                        self.upload_feedback.button_label(),
                        96.,
                        !self.upload_feedback.visible(),
                        false,
                    ),
                    if self.upload_feedback.visible() {
                        None
                    } else {
                        Some("upload")
                    },
                    self.upload_feedback.visible(),
                    h(Action::Upload),
                    true,
                );
            }
            c.button(
                Self::home_options(w),
                &clip_button(tr("Options"), Self::home_options(w).w, true, false),
                Some("gear"),
                false,
                h(Action::ToggleOptions),
                true,
            );
        }
    }
    pub fn render_focus(&self, c: &mut Canvas, targets: &[Target]) {
        if self.keyboard_focus {
            if let Some(t) = targets.iter().find(|t| Some(t.action) == self.hovered) {
                c.outline(
                    Rect::new(t.rect.x - 2., t.rect.y - 2., t.rect.w + 4., t.rect.h + 4.),
                    7.,
                    ui::focus_color(),
                    1.5,
                );
            }
        }
    }
    pub fn render_menu(&self, c: &mut Canvas, w: f32) {
        if self.menu == Menu::UploadConfirm {
            let x = (w - 360.) / 2.;
            c.round(Rect::new(x, 82., 360., 158.), 12., ui::panel(), 1.);
            c.icon("upload", x + 18., 99., 20., ui::accent());
            let (title, size) = fitted(tr("Create a public image link?"), 16., 300.);
            c.label(x + 48., 99., &title, size, ui::ink());
            let (line, size) = fitted(
                &trf(
                    "Your image will be uploaded to {host}.",
                    &[("host", &crate::i18n::tr(self.workflow.upload_host.label()))],
                ),
                13.,
                324.,
            );
            c.label(x + 18., 137., &line, size, ui::ink());
            let (line, size) = fitted(tr(self.workflow.upload_host.disclosure()), 12., 324.);
            c.label(x + 18., 159., &line, size, ui::muted());
            for t in self.menu_targets(w) {
                c.button(
                    t.rect,
                    &clip_button(
                        if t.action == Action::CancelUpload {
                            tr("Cancel")
                        } else {
                            tr("Upload publicly")
                        },
                        t.rect.w,
                        false,
                        false,
                    ),
                    None,
                    t.action == Action::ConfirmPublicUpload,
                    self.hovered == Some(t.action),
                    true,
                );
            }
            self.render_focus(c, &self.menu_targets(w));
            return;
        }
        let targets = self.menu_targets(w);
        if targets.is_empty() {
            return;
        }
        let first = targets[0].rect;
        let top = if self.menu == Menu::Options || self.menu == Menu::Hosts {
            55.
        } else {
            first.y - 4.
        };
        c.round(
            Rect::new(
                first.x - 4.,
                top,
                first.w + 8.,
                targets.last().unwrap().rect.y + targets.last().unwrap().rect.h + 4. - top,
            ),
            10.,
            ui::panel(),
            1.0,
        );
        if self.menu == Menu::Options {
            for (label, y) in [
                (tr("Capture"), 60.),
                (tr("Sharing"), 169.),
                (tr("App"), 250.),
            ] {
                c.label(first.x + 12., y, label, 11., ui::muted());
            }
            c.round(
                Rect::new(
                    first.x + 10.,
                    targets.last().unwrap().rect.y - 1.,
                    first.w - 20.,
                    1.,
                ),
                0.,
                ui::muted(),
                0.16,
            );
        }
        if self.menu == Menu::Hosts {
            c.label(
                first.x + 12.,
                61.,
                tr("Image host · No setup needed"),
                11.,
                ui::muted(),
            );
        }
        self.render_focus(c, &targets);
        for t in targets {
            if self.hovered == Some(t.action) {
                c.round(t.rect, 5., (255, 255, 255), 0.09);
            }
            let (label, selected) = match t.action {
                Action::Mode(m) => (
                    match m {
                        CaptureMode::Region => tr("Rectangle").into(),
                        CaptureMode::Window => tr("Window").into(),
                        CaptureMode::FullScreen => tr("Full screen").into(),
                    },
                    m == self.mode,
                ),
                Action::SetDelay(s) => (
                    if s == 0 {
                        tr("No delay").into()
                    } else {
                        trf("{seconds} seconds", &[("seconds", &s)])
                    },
                    s == self.delay,
                ),
                Action::Preview => (
                    tr("Open editor after capture").into(),
                    self.workflow.open_preview,
                ),
                Action::AutoSave => (tr("Auto-save screenshots").into(), self.workflow.auto_save),
                Action::ConfirmUpload => (
                    tr("Confirm before uploading").into(),
                    self.workflow.confirm_upload,
                ),
                Action::Connect => (tr("Image host").into(), false),
                Action::SetHost(host) => (
                    crate::i18n::tr(host.label()).into(),
                    self.workflow.upload_host == host,
                ),
                Action::History => (tr("Capture history").into(), false),
                Action::Record => (
                    if self.video_recording {
                        tr("Stop screen recording").into()
                    } else {
                        tr("Record screen").into()
                    },
                    false,
                ),
                Action::Settings => (tr("Settings & appearance").into(), false),
                Action::Quit => (tr("Quit Snipping Tool UL").into(), false),
                _ => continue,
            };
            let icon = match t.action {
                Action::Mode(CaptureMode::Region) => "crop",
                Action::Mode(CaptureMode::Window) => "window",
                Action::Mode(CaptureMode::FullScreen) => "screen",
                Action::SetDelay(_) => "clock",
                Action::Preview => "preview",
                Action::AutoSave => "save",
                Action::ConfirmUpload | Action::Connect | Action::SetHost(_) => "upload",
                Action::History => "history",
                Action::Record => "screen",
                Action::Quit => "power",
                _ => "gear",
            };
            c.icon(
                icon,
                t.rect.x + 10.,
                t.rect.y + t.rect.h / 2. - 8.,
                16.,
                ui::muted(),
            );
            let (label, size) = fitted(&label, 13., t.rect.w - 36. - 56.);
            c.label(
                t.rect.x + 36.,
                t.rect.y + if self.menu == Menu::Hosts { 3. } else { 7. },
                &label,
                size,
                ui::ink(),
            );
            if let Action::SetHost(host) = t.action {
                let detail = match host {
                    crate::upload::UploadHost::Catbox => tr("No account · Original PNG"),
                    crate::upload::UploadHost::Freeimage => {
                        tr("Public sharing · May appear on the host's site")
                    }
                    _ => tr("Temporary · Deletes automatically"),
                };
                let (detail, size) = fitted(detail, 10., t.rect.w - 44.);
                c.label(t.rect.x + 36., t.rect.y + 22., &detail, size, ui::muted());
            }
            if matches!(
                t.action,
                Action::Preview | Action::AutoSave | Action::ConfirmUpload
            ) {
                let r = Rect::new(t.rect.x + t.rect.w - 40., t.rect.y + 8., 30., 16.);
                c.round(
                    r,
                    8.,
                    if selected {
                        ui::accent()
                    } else {
                        crate::theme::bg_3()
                    },
                    1.,
                );
                c.round(
                    Rect::new(r.x + if selected { 16. } else { 2. }, r.y + 2., 12., 12.),
                    6.,
                    if selected {
                        crate::theme::text_on_accent()
                    } else {
                        ui::muted()
                    },
                    1.,
                );
                c.label(
                    r.x - 26.,
                    r.y + 1.,
                    if selected { tr("On") } else { tr("Off") },
                    11.,
                    ui::muted(),
                );
            } else if t.action == Action::Connect {
                c.label(
                    t.rect.x + t.rect.w
                        - 28.
                        - ui::measure(self.workflow.upload_host.name(), 12. * c.scale) / c.scale,
                    t.rect.y + 8.,
                    self.workflow.upload_host.name(),
                    12.,
                    ui::muted(),
                );
                c.icon(
                    "right",
                    t.rect.x + t.rect.w - 23.,
                    t.rect.y + 9.,
                    14.,
                    ui::muted(),
                );
            } else if t.action == Action::Settings || t.action == Action::History {
                if t.action == Action::History {
                    let r = Rect::new(t.rect.x + t.rect.w - 122., t.rect.y + 6., 94., 20.);
                    c.round(r, 6., crate::theme::bg_3(), 1.);
                    let (state_text, size) = fitted(
                        if self.history_enabled {
                            tr("Currently on")
                        } else {
                            tr("Currently off")
                        },
                        11.,
                        r.w - 8.,
                    );
                    c.centered_in(
                        r,
                        &state_text,
                        size,
                        if self.history_enabled {
                            ui::focus_color()
                        } else {
                            ui::muted()
                        },
                    );
                }
                c.icon(
                    "right",
                    t.rect.x + t.rect.w - 23.,
                    t.rect.y + 9.,
                    14.,
                    ui::muted(),
                );
            } else if selected {
                c.icon(
                    "check",
                    t.rect.x + t.rect.w - 26.,
                    t.rect.y + t.rect.h / 2. - 7.,
                    14.,
                    (149, 198, 169),
                );
            }
        }
    }
    pub fn render_hint(&self, c: &mut Canvas, w: f32, editor: bool) {
        if self.menu != Menu::None
            || self.connecting
            || (self.hovered == Some(Action::Upload) && self.upload_feedback.visible())
        {
            return;
        }
        if let Some(t) = self
            .bar_targets(w, editor)
            .iter()
            .find(|t| Some(t.action) == self.hovered)
        {
            let text = match t.action {
                Action::New => tr("Start a new capture"),
                Action::ToggleModes => tr("Choose rectangle, window, or full screen"),
                Action::ToggleDelay => tr("Wait before starting a capture"),
                Action::Upload => tr("Upload publicly and copy a share link"),
                Action::ToggleOptions => tr("Capture preferences, sharing, and settings"),
                Action::Button(22) if self.copied => {
                    tr("Copied as shown. Drag this button into an app to drop a file")
                }
                Action::Button(22) => {
                    tr("Click to copy (Ctrl+C), or drag into an app to drop a file")
                }
                Action::Button(23) => tr("Save image with annotations (Ctrl+S)"),
                _ => return,
            };
            c.hint(t.rect, text, false);
        }
    }
    pub fn render(&self, p: &mut Pixmap) {
        ui::glass_fill(p);
        let scale = p.width() as f32 / WIDTH as f32;
        let mut icons = self.icons.borrow_mut();
        let mut c = Canvas {
            pixmap: p,
            scale,
            icons: &mut icons,
        };
        self.render_bar(&mut c, WIDTH as f32, false);
        if self.connecting {
            let (title, size) = fitted(tr("Optional Imgur connection"), 19., 452.);
            c.label(104., 103., &title, size, ui::ink());
            let (note, size) = fitted(
                tr("Default uploads need no setup. Clear this field to use Catbox."),
                12.,
                452.,
            );
            c.label(104., 137., &note, size, ui::muted());
            c.round(Rect::new(104., 171., 452., 40.), 7., ui::panel(), 0.85);
            c.label(
                116.,
                183.,
                &format!("{}|", self.draft.chars().take(48).collect::<String>()),
                14.,
                ui::ink(),
            );
            c.button(
                Rect::new(104., 236., 146., 32.),
                &clip_button(tr("Save connection"), 146., false, false),
                None,
                true,
                self.hovered == Some(Action::SaveConnection),
                true,
            );
            c.button(
                Rect::new(260., 236., 86., 32.),
                &clip_button(tr("Cancel"), 86., false, false),
                None,
                false,
                self.hovered == Some(Action::CancelConnection),
                true,
            );
        } else if self.menu == Menu::None {
            // The upload result panel covers the right of this line.
            let shortcut = match &self.repeat_hotkey {
                Some(repeat) if !self.upload_feedback.visible() => trf(
                    "Shortcut  {hotkey}   Same area  {repeat}",
                    &[("hotkey", &self.hotkey), ("repeat", repeat)],
                ),
                _ => trf("Shortcut  {hotkey}", &[("hotkey", &self.hotkey)]),
            };
            c.label(20., 77., &shortcut, 12., ui::ink());
            let label = if self.status.is_empty() {
                if self.workflow.open_preview {
                    tr("Copies immediately · Opens preview")
                } else {
                    tr("Copies immediately · Preview off")
                }
            } else {
                &self.status
            };
            // Bound the status so it cannot collide with long/custom hotkeys.
            let available =
                (638. - 20. - ui::measure(&shortcut, 12. * scale) / scale - 24.).max(0.);
            let mut label: String = label.chars().take(48).collect();
            while ui::measure(&label, 11. * scale) / scale > available {
                label.pop();
            }
            let width = ui::measure(&label, 11. * scale) / scale;
            if let Some((r, text)) = self.update_link() {
                // Replaces the idle hint; a real status message still wins.
                c.label(r.x + 4., 78., &text, 11., ui::accent());
                if self.hovered == Some(Action::OpenUpdate) {
                    c.round(Rect::new(r.x + 4., 93., r.w - 8., 1.), 0., ui::accent(), 1.);
                }
            } else if !self.upload_feedback.visible() {
                c.label(638. - width, 78., &label, 11., ui::muted());
            }
        }
        if !self.connecting {
            self.render_menu(&mut c, WIDTH as f32);
            self.render_hint(&mut c, WIDTH as f32, false);
            self.render_upload_feedback(&mut c, WIDTH as f32, false);
            if self.menu == Menu::None {
                self.render_focus(&mut c, &self.bar_targets(WIDTH as f32, false));
            }
        }
    }
}
pub fn step_focus(model: &mut Model, targets: &[Target], direction: i32) {
    let targets: Vec<_> = targets
        .iter()
        .filter(|t| t.action != Action::UploadFeedbackBody)
        .copied()
        .collect();
    if targets.is_empty() {
        return;
    }
    let n = targets.len() as i32;
    let i = targets
        .iter()
        .position(|t| Some(t.action) == model.hovered)
        .map(|i| i as i32);
    let next = match i {
        Some(i) => (i + direction).rem_euclid(n),
        None => {
            if direction < 0 {
                n - 1
            } else {
                0
            }
        }
    };
    model.hovered = Some(targets[next as usize].action);
    model.keyboard_focus = true;
}
pub struct LauncherWindow {
    pub window: Arc<Window>,
    surface: crate::native_surface::Surface,
    pixmap: Pixmap,
    pub model: Model,
    pub pointer: Point,
}
impl LauncherWindow {
    pub fn create(event_loop: &ActiveEventLoop, model: Model) -> Result<Self, String> {
        let window = Arc::new(
            event_loop
                .create_window(crate::ui::not_a_drop_target(
                    WindowAttributes::default()
                        .with_title("Snipping Tool UL")
                        .with_inner_size(winit::dpi::LogicalSize::new(WIDTH, model.height()))
                        .with_resizable(false)
                        .with_visible(false),
                ))
                .map_err(|e| e.to_string())?,
        );
        let surface = crate::native_surface::Surface::new(window.clone())?;
        let height = model.height();
        Ok(Self {
            window,
            surface,
            pixmap: Pixmap::new(WIDTH, height).ok_or("Home allocation failed")?,
            model,
            pointer: Point::new(-1., -1.),
        })
    }
    pub fn render(&mut self) -> Result<(), String> {
        let desired = winit::dpi::LogicalSize::new(WIDTH, self.model.height())
            .to_physical::<u32>(self.window.scale_factor());
        if self.window.inner_size() != desired {
            let _ = self.window.request_inner_size(desired);
        }
        let s = self.window.inner_size();
        if s.width == 0 || s.height == 0 {
            return Ok(());
        }
        if (self.pixmap.width(), self.pixmap.height()) != (s.width, s.height) {
            self.pixmap = Pixmap::new(s.width, s.height).ok_or("Home allocation failed")?;
        }
        self.model.render(&mut self.pixmap);
        // render starts with a full glass_fill, so the frame is swizzled in
        // place instead of kept as a second full-size BGRA copy.
        self.surface.present_consumed(&mut self.pixmap)
    }
    pub fn point(&self, x: f64, y: f64) -> Point {
        let s = self.window.inner_size();
        // Match Canvas's width-based DPI scale, including a pending height change.
        let scale = s.width.max(1) as f64 / WIDTH as f64;
        Point::new((x / scale) as f32, (y / scale) as f32)
    }
}
pub fn style_window(window: &Window) -> bool {
    window.set_window_icon(window_icon());
    let mut caption_theme_applied = false;
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::{Foundation::HWND, Graphics::Dwm::*};
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                unsafe {
                    let hwnd = HWND(h.hwnd.get() as _);
                    let dark = u32::from(crate::theme::mode() == crate::theme::ThemeMode::Dark);
                    let corners = 2u32;
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        &dark as *const _ as _,
                        4,
                    );
                    // Respect system high contrast rather than overriding its caption colors.
                    use windows::Win32::UI::{Accessibility::*, WindowsAndMessaging::*};
                    let mut high = HIGHCONTRASTW {
                        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
                        ..Default::default()
                    };
                    let high_contrast = SystemParametersInfoW(
                        SPI_GETHIGHCONTRAST,
                        high.cbSize,
                        Some(&mut high as *mut _ as _),
                        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                    )
                    .is_ok()
                        && high.dwFlags & HCF_HIGHCONTRASTON != HIGHCONTRASTW_FLAGS(0);
                    if !high_contrast {
                        caption_theme_applied = true;
                        let color_ref = |rgb: (u8, u8, u8)| {
                            rgb.0 as u32 | (rgb.1 as u32) << 8 | (rgb.2 as u32) << 16
                        };
                        // Windows' default acrylic caption can become warm gray.
                        // Keep a consistent themed header with either presenter.
                        let caption = color_ref(ui::base());
                        for (attribute, color) in [
                            (DWMWA_CAPTION_COLOR, caption),
                            (DWMWA_TEXT_COLOR, color_ref(ui::ink())),
                            (DWMWA_BORDER_COLOR, color_ref(ui::base())),
                        ] {
                            caption_theme_applied &=
                                DwmSetWindowAttribute(hwnd, attribute, &color as *const _ as _, 4)
                                    .is_ok();
                        }
                    }
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &corners as *const _ as _,
                        4,
                    );
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
    caption_theme_applied
}
/// Pre-rendered authored logo: no SVG parsing or PNG decode during window creation.
pub fn window_icon() -> Option<winit::window::Icon> {
    static ICON: std::sync::LazyLock<Option<winit::window::Icon>> =
        std::sync::LazyLock::new(|| {
            winit::window::Icon::from_rgba(logo_rgba().to_vec(), 64, 64).ok()
        });
    ICON.clone()
}
pub fn logo_rgba() -> &'static [u8; 64 * 64 * 4] {
    include_bytes!("../assets/ul-icon.rgba")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_rows_are_disjoint_and_inside_home() {
        let mut home = Model::new(WorkflowConfig::default(), String::new());
        home.menu = Menu::Options;
        let targets = home.menu_targets(WIDTH as f32);
        assert_eq!(
            targets.iter().any(|t| t.action == Action::Record),
            cfg!(windows)
        );
        assert!(
            targets.last().unwrap().rect.y + targets.last().unwrap().rect.h + 4. <= HEIGHT as f32
        );
        for pair in targets.windows(2) {
            assert!(pair[0].rect.y + pair[0].rect.h < pair[1].rect.y);
        }
        for target in targets {
            assert_eq!(
                home.hit(Point::new(
                    target.rect.x + target.rect.w / 2.,
                    target.rect.y + target.rect.h / 2.,
                )),
                Some(target.action)
            );
        }
    }
}
