//! Small native recording controls. Never show the window unless Windows
//! accepts WDA_EXCLUDEFROMCAPTURE, so it cannot appear inside the video.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes, WindowLevel};

use super::timeline::RecordingControl;
use super::voice::Sources;
use super::windows_capture::RecordingTarget;
use crate::geometry::Point;
use crate::i18n::tr;
use crate::icons::IconCache;
use crate::launcher::fitted;
use crate::native_surface::Surface;
use crate::theme;
use crate::ui::{Canvas, Rect};

const WIDTH: u32 = 404;
const HEIGHT: u32 = 84;
const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    TogglePause,
    Stop,
}

/// Only visible changes should invalidate the software-rendered surface.
#[derive(Clone, Copy, PartialEq)]
struct BarState {
    ready: bool,
    paused: bool,
    stopping: bool,
    seconds: u64,
    peaks: (f32, f32),
    theme: theme::ThemeMode,
    language: usize,
}

impl BarState {
    fn read(control: &RecordingControl, peaks: (f32, f32)) -> Self {
        Self {
            ready: control.ready(),
            paused: control.paused(),
            stopping: control.stopped(),
            seconds: control.elapsed_seconds(),
            peaks,
            theme: theme::mode(),
            language: crate::i18n::current_index(),
        }
    }
}

pub struct RecordingBar {
    pub window: Arc<Window>,
    surface: Surface,
    pixmap: Pixmap,
    icons: IconCache,
    hover: Action,
    last_drawn: Option<BarState>,
    control: Arc<RecordingControl>,
    sources: Sources,
    next_tick: Instant,
    peaks: (f32, f32),
}

fn pause_rect() -> Rect {
    Rect::new(156., 8., 114., 34.)
}

fn stop_rect() -> Rect {
    Rect::new(278., 8., 118., 34.)
}

fn hit_test(pointer: Point) -> Action {
    if stop_rect().contains(pointer) {
        Action::Stop
    } else if pause_rect().contains(pointer) {
        Action::TogglePause
    } else {
        Action::None
    }
}

fn exclude_from_capture(window: &Window) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    let handle = window.window_handle().map_err(|e| e.to_string())?;
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return Err("Recording controls require a Windows HWND".into());
    };
    let hwnd = HWND(raw.hwnd.get() as _);
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }
        .map_err(|e| format!("Cannot exclude recording controls from capture: {e}"))?;
    let mut affinity = 0u32;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }
        .map_err(|e| format!("Cannot verify capture exclusion: {e}"))?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err("Windows did not enable recording control exclusion".into());
    }
    Ok(())
}

impl RecordingBar {
    pub fn create(
        event_loop: &ActiveEventLoop,
        target: RecordingTarget,
        control: Arc<RecordingControl>,
        sources: Sources,
    ) -> Result<Self, String> {
        let (cx, cy) = match target {
            RecordingTarget::Region(r) => (
                i64::from(r.x) + i64::from(r.width) / 2,
                i64::from(r.y) + i64::from(r.height) / 2,
            ),
            RecordingTarget::Window(w) => (
                i64::from(w.rect.0) + i64::from(w.rect.2) / 2,
                i64::from(w.rect.1) + i64::from(w.rect.3) / 2,
            ),
        };
        let monitor = event_loop
            .available_monitors()
            .find(|monitor| {
                let p = monitor.position();
                let s = monitor.size();
                cx >= i64::from(p.x)
                    && cx < i64::from(p.x) + i64::from(s.width)
                    && cy >= i64::from(p.y)
                    && cy < i64::from(p.y) + i64::from(s.height)
            })
            .or_else(|| event_loop.primary_monitor());
        let mut attrs = WindowAttributes::default()
            .with_title(tr("Screen recording"))
            .with_inner_size(winit::dpi::LogicalSize::new(WIDTH, HEIGHT))
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_skip_taskbar(true);
        if let Some(monitor) = monitor {
            let p = monitor.position();
            let s = monitor.size();
            let width = (f64::from(WIDTH) * monitor.scale_factor()).round() as i32;
            attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(
                p.x + (s.width as i32 - width).max(0) / 2,
                p.y + 12,
            ));
        }
        let window = Arc::new(
            event_loop
                .create_window(crate::ui::not_a_drop_target(attrs))
                .map_err(|e| e.to_string())?,
        );
        let surface = Surface::new(window.clone())?;
        exclude_from_capture(&window)?;
        let mut bar = Self {
            window,
            surface,
            pixmap: Pixmap::new(WIDTH, HEIGHT).ok_or("Recording bar allocation failed")?,
            icons: IconCache::new(),
            hover: Action::None,
            last_drawn: None,
            control,
            sources,
            next_tick: Instant::now() + TICK,
            peaks: (0.0, 0.0),
        };
        bar.render()?;
        // Presentation may have fallen back to a different window style.
        exclude_from_capture(&bar.window)?;
        bar.window.set_visible(true);
        bar.window.request_redraw();
        Ok(bar)
    }

    pub fn next_tick(&self) -> Instant {
        self.next_tick
    }

    pub fn tick(&mut self, now: Instant) {
        if now >= self.next_tick {
            self.next_tick = now + TICK;
            self.peaks = self.control.take_audio_peaks();
            if self.last_drawn != Some(BarState::read(&self.control, self.peaks)) {
                self.window.request_redraw();
            }
        }
    }

    fn set_hover(&mut self, hover: Action) {
        if self.hover != hover {
            self.hover = hover;
            self.window.request_redraw();
        }
    }

    pub fn event(&mut self, event: &WindowEvent) -> Action {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = f64::from(self.window.inner_size().width.max(1)) / f64::from(WIDTH);
                let point = Point::new((position.x / scale) as f32, (position.y / scale) as f32);
                self.set_hover(hit_test(point));
            }
            WindowEvent::CursorLeft { .. } => self.set_hover(Action::None),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self.hover == Action::Stop && !self.control.stopped() {
                    return Action::Stop;
                }
                if self.hover == Action::TogglePause
                    && self.control.ready()
                    && !self.control.stopped()
                {
                    return Action::TogglePause;
                }
                let _ = self.window.drag_window();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if event.logical_key == Key::Named(NamedKey::Space) && self.control.ready() {
                    return Action::TogglePause;
                }
                if event.logical_key == Key::Named(NamedKey::Escape) {
                    return Action::Stop;
                }
            }
            WindowEvent::CloseRequested => return Action::Stop,
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => {
                if let Err(error) = self.render() {
                    tracing::warn!("Could not draw recording controls: {error}");
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn render(&mut self) -> Result<(), String> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        if (self.pixmap.width(), self.pixmap.height()) != (size.width, size.height) {
            self.pixmap =
                Pixmap::new(size.width, size.height).ok_or("Recording bar allocation failed")?;
        }
        let bg = theme::bg_1();
        self.pixmap
            .fill(tiny_skia::Color::from_rgba8(bg.0, bg.1, bg.2, 255));
        let scale = size.width as f32 / WIDTH as f32;
        let mut c = Canvas {
            pixmap: &mut self.pixmap,
            scale,
            icons: &mut self.icons,
        };
        let state = BarState::read(&self.control, self.peaks);
        let paused = state.paused;
        let ready = state.ready;
        let stopping = state.stopping;
        let dot = if paused {
            (233, 176, 80)
        } else if ready && !stopping {
            (230, 83, 87)
        } else {
            theme::text_muted()
        };
        c.round(Rect::new(12., 20., 10., 10.), 5., dot, 1.);
        c.centered_in(
            Rect::new(26., 8., 122., 34.),
            &super::mix::format_duration(state.seconds),
            19.,
            theme::text_normal(),
        );

        let pause = pause_rect();
        let stop = stop_rect();
        let pause_enabled = ready && !stopping;
        let pause_bg = if pause_enabled && self.hover == Action::TogglePause {
            theme::bg_4()
        } else {
            theme::bg_3()
        };
        c.round(pause, 7., pause_bg, 1.);
        let label = if paused { tr("Resume") } else { tr("Pause") };
        let (label, font) = fitted(label, 13., pause.w - 12.);
        c.centered_in(
            pause,
            &label,
            font,
            if pause_enabled {
                theme::text_normal()
            } else {
                theme::text_muted()
            },
        );
        c.round(
            stop,
            7.,
            if stopping {
                theme::bg_3()
            } else if self.hover == Action::Stop {
                (183, 48, 53)
            } else {
                (157, 43, 48)
            },
            1.,
        );
        let (label, font) = fitted(tr("Stop"), 13., stop.w - 12.);
        c.centered_in(
            stop,
            &label,
            font,
            if stopping {
                theme::text_muted()
            } else {
                (255, 255, 255)
            },
        );
        draw_meter(
            &mut c,
            12.,
            tr("Microphone"),
            self.sources.microphone,
            self.peaks.0,
        );
        draw_meter(
            &mut c,
            206.,
            tr("PC sound"),
            self.sources.pc_sound,
            self.peaks.1,
        );
        self.surface.present_consumed(&mut self.pixmap)?;
        self.last_drawn = Some(state);
        Ok(())
    }
}

fn draw_meter(c: &mut Canvas<'_>, x: f32, title: &str, enabled: bool, peak: f32) {
    let (title, size) = fitted(title, 11., 136.);
    c.label(
        x,
        48.,
        &title,
        size,
        if enabled {
            theme::text_normal()
        } else {
            theme::text_muted()
        },
    );
    c.centered_in(
        Rect::new(x + 140., 46., 42., 20.),
        if enabled { tr("On") } else { tr("Off") },
        10.,
        theme::text_muted(),
    );
    c.round(Rect::new(x, 69., 182., 5.), 2.5, theme::bg_3(), 1.);
    if enabled {
        let width = 182. * peak.clamp(0.0, 1.0);
        if width > 0. {
            c.round(Rect::new(x, 69., width, 5.), 2.5, theme::accent(), 1.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn pointer_motion_only_changes_hover_at_button_edges() {
        let mut previous = Action::None;
        let mut changes = Vec::new();
        for x in 0..WIDTH {
            let hover = hit_test(Point::new(x as f32, 20.));
            if hover != previous {
                changes.push(hover);
                previous = hover;
            }
        }
        assert_eq!(
            changes,
            [
                Action::TogglePause,
                Action::None,
                Action::Stop,
                Action::None
            ]
        );
    }

    #[test]
    fn ticks_only_invalidate_visible_recording_changes() {
        let control = RecordingControl::new(Arc::new(AtomicBool::new(false)));
        // Other tests can change global language and theme concurrently.
        let state = || BarState {
            theme: theme::ThemeMode::Dark,
            language: 0,
            ..BarState::read(&control, (0., 0.))
        };
        let starting = state();
        control.mark_ready();
        let active = state();
        assert!(starting != active);
        control.publish_elapsed(9_999_999);
        assert!(state() == active);
        let loud = BarState {
            peaks: (0.5, 0.),
            ..active
        };
        assert!(loud != active);
        control.publish_elapsed(10_000_000);
        let elapsed = state();
        assert!(elapsed != active);
        control.toggle_at(10_000_000).unwrap();
        let paused = state();
        assert!(paused != elapsed);
        control.request_stop();
        assert!(state() != paused);
    }
}
