//! winit `ApplicationHandler` for the windowed shell and the screensaver
//! modes. Owns one `View` (window + GPU state + simulation `Engine`) per
//! window: a single resizable window in `Mode::Windowed`, one borderless
//! fullscreen window per monitor in `Mode::Fullscreen`, and one child
//! window inside a foreign parent in `Mode::Preview` (Windows only).
//!
//! Each redraw advances the engine using the configured `TimeMode`:
//! `realtime` derives dt from `Instant` and `wall_now` from
//! `SystemTime::now()`; `deterministic` advances `wall_now` by `fixed_dt`
//! per frame from `time_anchor` and skips the dt clamp; `frozen` pins both
//! to `time_anchor` with dt=0.
//!
//! Resize policy: rebuilds the `Engine` from scratch (preserving `seed`)
//! whenever the surface dimensions change. The skyline geometry is
//! resolution-dependent, so regenerating is the simplest correct option;
//! skyline generation is cheap, so even drag-resize stays smooth.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use starry_core::{
    config::{Config, TimeMode},
    engine::Engine,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    window::{Fullscreen, Window, WindowAttributes, WindowId},
};

use crate::gpu::{GpuContext, WindowedGpu};

/// How far (physical px) the mouse may drift before a fullscreen
/// screensaver exits. Windows and some mice emit tiny spurious moves when
/// the saver starts, so "any motion" would exit immediately.
const MOUSE_EXIT_THRESHOLD_PX: f64 = 10.0;

/// Ignore fullscreen exit-on-input events briefly after startup. On Windows
/// 11, borderless fullscreen creation emits a burst of resize/move events
/// that shift window-local cursor coordinates, and clicking "Preview" in
/// Screen Saver Settings leaves the user's hand on the mouse momentarily.
const STARTUP_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Ordinary resizable window (`starry-app`).
    Windowed,
    /// Borderless fullscreen on every monitor; any user input exits.
    Fullscreen,
    /// Child of the given native window (Windows `HWND`): the Screen Saver
    /// Settings preview box. Exits when the parent destroys us.
    Preview(isize),
}

struct View {
    window: Arc<Window>,
    gpu: WindowedGpu,
    engine: Engine,
    /// Monotonic counter advanced once per redraw in
    /// `TimeMode::Deterministic` to compute `wall_now = anchor + n × dt`.
    /// Reset on engine rebuild so the timeline restarts from the anchor.
    frame_count: u64,
    /// First cursor position seen (fullscreen mode exit-on-move baseline).
    cursor_origin: Option<PhysicalPosition<f64>>,
}

pub struct App {
    config: Config,
    mode: Mode,
    views: HashMap<WindowId, View>,
    /// Shared instance/adapter/device, created with the first window.
    gpu: Option<GpuContext>,
    started: bool,
    started_at: Option<Instant>,
    /// When the next redraw is due under the `max_fps` cap.
    next_frame_at: Option<Instant>,
}

impl App {
    pub fn new(config: Config, mode: Mode) -> Self {
        Self {
            config,
            mode,
            views: HashMap::new(),
            gpu: None,
            started: false,
            started_at: None,
            next_frame_at: None,
        }
    }

    fn window_attributes(&self, event_loop: &ActiveEventLoop) -> Vec<WindowAttributes> {
        let base = Window::default_attributes().with_title("Starry Night");
        match self.mode {
            Mode::Windowed => {
                vec![base.with_inner_size(PhysicalSize::new(self.config.width, self.config.height))]
            }
            Mode::Fullscreen => {
                let monitors: Vec<_> = event_loop.available_monitors().collect();
                if monitors.is_empty() {
                    return vec![base.with_fullscreen(Some(Fullscreen::Borderless(None)))];
                }
                monitors
                    .into_iter()
                    .map(|m| {
                        base.clone()
                            .with_decorations(false)
                            .with_fullscreen(Some(Fullscreen::Borderless(Some(m))))
                    })
                    .collect()
            }
            Mode::Preview(hwnd) => preview_attributes(base, hwnd).into_iter().collect(),
        }
    }

    fn add_view(&mut self, window: Window) -> Result<(), Box<dyn std::error::Error>> {
        let window = Arc::new(window);
        if self.mode == Mode::Fullscreen {
            window.set_cursor_visible(false);
        }
        let surface = match &self.gpu {
            Some(ctx) => ctx.create_surface(window.clone())?,
            None => {
                let (ctx, surface) = GpuContext::new(window.clone())?;
                self.gpu = Some(ctx);
                surface
            }
        };
        let ctx = self.gpu.as_ref().expect("GpuContext initialised above");
        let gpu = WindowedGpu::new(ctx, window.clone(), surface, &self.config);
        let size = gpu.size();
        let engine = Engine::new(config_with_dims(&self.config, size.width, size.height));
        log::info!(
            "engine initialised at {}x{} (seed={})",
            size.width,
            size.height,
            self.config.seed
        );
        self.views.insert(
            window.id(),
            View {
                window,
                gpu,
                engine,
                frame_count: 0,
                cursor_origin: None,
            },
        );
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;

        let attrs = self.window_attributes(event_loop);
        if attrs.is_empty() {
            log::error!("no window could be created for mode {:?}", self.mode);
            event_loop.exit();
            return;
        }
        for a in attrs {
            match event_loop.create_window(a) {
                Ok(w) => {
                    if let Err(e) = self.add_view(w) {
                        log::error!("GPU setup failed: {e}");
                    }
                }
                Err(e) => log::error!("create window: {e}"),
            }
        }
        if self.views.is_empty() {
            event_loop.exit();
        } else {
            self.started_at = Some(Instant::now());
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.mode == Mode::Fullscreen
            && past_startup_grace(self.started_at, Instant::now())
            && let Some(view) = self.views.get_mut(&id)
            && is_exit_input(&event, &mut view.cursor_origin)
        {
            log::info!("user input ({event:?}); exiting screensaver");
            event_loop.exit();
            return;
        }

        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                // Closing any fullscreen window ends the whole saver; in
                // other modes there is only one window anyway.
                self.views.remove(&id);
                if self.views.is_empty() || self.mode == Mode::Fullscreen {
                    log::info!("window closed; exiting");
                    event_loop.exit();
                }
            }

            WindowEvent::Moved(_) => {
                if let Some(view) = self.views.get_mut(&id) {
                    view.cursor_origin = None;
                }
            }

            WindowEvent::Resized(new_size) => {
                let Some(view) = self.views.get_mut(&id) else {
                    return;
                };
                // Resizing shifts window-local cursor coordinates; re-anchor
                // on the next move so the resize itself can't trip exit-on-move.
                view.cursor_origin = None;
                if new_size.width == 0 || new_size.height == 0 {
                    return;
                }
                // Use the size `gpu.resize` actually applied (after any
                // max-texture-dimension clamp) so the engine matches the
                // surface dimensions exactly.
                let actual = view.gpu.resize(new_size);
                if view.engine.width() != actual.width || view.engine.height() != actual.height {
                    let rebuilt = config_with_dims(&self.config, actual.width, actual.height);
                    view.engine = Engine::new(rebuilt);
                    view.frame_count = 0;
                    log::info!(
                        "engine rebuilt at {}x{} (seed preserved)",
                        actual.width,
                        actual.height
                    );
                }
                view.window.request_redraw();
            }

            WindowEvent::RedrawRequested => {
                let Some(view) = self.views.get_mut(&id) else {
                    return;
                };
                let frame_output = match self.config.time_mode {
                    TimeMode::Realtime => view.engine.frame(SystemTime::now()),
                    TimeMode::Deterministic => {
                        let wall_now = deterministic_wall_now(&self.config, view.frame_count);
                        view.frame_count = view.frame_count.saturating_add(1);
                        view.engine.frame_with_dt(self.config.fixed_dt, wall_now)
                    }
                    TimeMode::Frozen => {
                        let anchor = UNIX_EPOCH + Duration::from_secs(self.config.time_anchor);
                        view.engine.frame_with_dt(0.0, anchor)
                    }
                };
                view.gpu.render(frame_output);
            }

            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Pace redraws to `max_fps`. Presentation is vsync'd (Fifo), so a
        // cap at or above the refresh rate changes nothing; below it we
        // sleep until the next frame is due instead of redrawing at once.
        let period = Duration::from_secs_f64(1.0 / f64::from(self.config.max_fps));
        let now = Instant::now();
        let due = *self.next_frame_at.get_or_insert(now);
        if now < due {
            event_loop.set_control_flow(ControlFlow::WaitUntil(due));
            return;
        }
        // Step from the scheduled time so the average rate holds, but
        // never schedule in the past after a stall (no catch-up bursts).
        self.next_frame_at = Some((due + period).max(now));
        event_loop.set_control_flow(ControlFlow::Wait);
        for view in self.views.values() {
            view.window.request_redraw();
        }
    }
}

/// Does this event count as "the user is back" for a fullscreen saver?
fn is_exit_input(event: &WindowEvent, cursor_origin: &mut Option<PhysicalPosition<f64>>) -> bool {
    match event {
        // Synthetic key events are replayed by the OS for keys already held
        // when the window gained focus; they aren't new input.
        WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } => !is_synthetic && event.state == ElementState::Pressed,
        WindowEvent::MouseInput {
            state: ElementState::Pressed,
            ..
        }
        | WindowEvent::MouseWheel { .. }
        | WindowEvent::Touch(_) => true,
        WindowEvent::CursorMoved { position, .. } => cursor_moved(*position, cursor_origin),
        _ => false,
    }
}

fn past_startup_grace(started_at: Option<Instant>, now: Instant) -> bool {
    started_at.is_some_and(|t| now.saturating_duration_since(t) >= STARTUP_GRACE)
}

fn cursor_moved(
    position: PhysicalPosition<f64>,
    cursor_origin: &mut Option<PhysicalPosition<f64>>,
) -> bool {
    match cursor_origin {
        None => {
            *cursor_origin = Some(position);
            false
        }
        Some(o) => {
            let (dx, dy) = (position.x - o.x, position.y - o.y);
            dx.hypot(dy) > MOUSE_EXIT_THRESHOLD_PX
        }
    }
}

#[cfg(windows)]
fn preview_attributes(base: WindowAttributes, hwnd: isize) -> Option<WindowAttributes> {
    use std::num::NonZeroIsize;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    use winit::raw_window_handle::{RawWindowHandle, Win32WindowHandle};

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `hwnd` comes from the OS on our command line; GetClientRect
    // validates it and returns 0 for a bad handle, which we treat as fatal.
    if unsafe { GetClientRect(hwnd as _, &mut rect) } == 0 {
        log::error!("preview parent HWND {hwnd:#x} is not a valid window");
        return None;
    }
    let size = PhysicalSize::new(
        (rect.right - rect.left).max(1) as u32,
        (rect.bottom - rect.top).max(1) as u32,
    );
    let parent = RawWindowHandle::Win32(Win32WindowHandle::new(NonZeroIsize::new(hwnd)?));
    // SAFETY: the parent handle was just validated above and outlives our
    // child window (Windows destroys children before their parent).
    let attrs = unsafe { base.with_parent_window(Some(parent)) };
    Some(
        attrs
            .with_decorations(false)
            .with_inner_size(size)
            .with_position(PhysicalPosition::new(0, 0)),
    )
}

#[cfg(not(windows))]
fn preview_attributes(_base: WindowAttributes, _hwnd: isize) -> Option<WindowAttributes> {
    log::error!("preview mode (/p) is only supported on Windows");
    None
}

fn config_with_dims(base: &Config, width: u32, height: u32) -> Config {
    let mut c = base.clone();
    c.width = width;
    c.height = height;
    c
}

/// Compute `wall_now` for `TimeMode::Deterministic`. Negative or non-finite
/// `fixed_dt` is clamped to zero so `Duration::from_secs_f64` never panics.
fn deterministic_wall_now(cfg: &Config, frame_count: u64) -> SystemTime {
    let anchor = UNIX_EPOCH + Duration::from_secs(cfg.time_anchor);
    let elapsed = (cfg.fixed_dt * frame_count as f64).max(0.0);
    anchor + Duration::from_secs_f64(elapsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_grace_blocks_early_input() {
        let start = Instant::now();
        let half = start + Duration::from_millis(500);
        assert!(!past_startup_grace(None, start));
        assert!(!past_startup_grace(Some(start), half));
        assert!(past_startup_grace(Some(start), start + STARTUP_GRACE));
    }

    #[test]
    fn cursor_threshold_anchors_and_resets() {
        let pos = PhysicalPosition::new;
        let mut origin = None;
        assert!(!cursor_moved(pos(100.0, 100.0), &mut origin));
        assert!(!cursor_moved(pos(105.0, 105.0), &mut origin));
        assert!(cursor_moved(pos(120.0, 100.0), &mut origin));

        // Simulating a resize/move coordinate shift resets the baseline.
        origin = None;
        assert!(!cursor_moved(pos(2500.0, 1400.0), &mut origin));
    }
}
