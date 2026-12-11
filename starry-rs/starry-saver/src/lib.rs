//! C-FFI entry points loaded by the macOS `StarryNight.saver` bundle.
//!
//! The Swift `ScreenSaverView` subclass (`StarrySaverView.swift`) calls
//! these over the lifecycle of the screensaver:
//!
//! ```text
//! starry_create_with_toml(layer, w, h, toml) → opaque handle  // startAnimation
//! starry_frame(handle)                                        // animateOneFrame
//! starry_resize(handle, w, h)                                 // setFrameSize
//! starry_destroy(handle)                                      // stopAnimation
//! ```
//!
//! The handle is a heap-allocated [`SaverState`] cast to `*mut c_void`.
//! Every function is a no-op on a null handle.
//!
//! **Never unwind into the host.** These run inside Apple's
//! `legacyScreenSaver` process, and a Rust panic crossing an `extern "C"`
//! boundary aborts it. GPU setup failures are returned as a null handle
//! (the Swift side already handles that), and every entry point catches
//! panics; a handle that panicked mid-frame stops rendering instead of
//! taking the host down.
//!
//! The entire module is `#[cfg(target_os = "macos")]` so the crate compiles
//! to an empty cdylib on Linux/Windows (where the lint job runs).

#![cfg(target_os = "macos")]

use std::error::Error;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Instant, SystemTime};

use pollster::FutureExt as _;
use starry_core::config::Config;
use starry_core::engine::Engine;
use starry_core::gpu::{request_adapter, request_device};
use starry_core::surface::SurfaceRenderer;
use starry_core::toml_config::load_config_from_toml_str;

struct SaverState {
    config: Config,
    engine: Engine,
    renderer: SurfaceRenderer,
    last_frame: Instant,
    /// Set if a frame panicked; the handle then stops rendering.
    failed: bool,
}

impl SaverState {
    fn new(layer: *mut c_void, config: Config) -> Result<Self, Box<dyn Error>> {
        let instance = wgpu::Instance::default();
        // SAFETY: `layer` is a live CAMetalLayer owned by the Swift view,
        // which destroys this state before removing the layer.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
        }?;
        let adapter = request_adapter(
            &instance,
            wgpu::PowerPreference::HighPerformance,
            Some(&surface),
        )
        .block_on()?;
        let (device, queue) = request_device(&adapter, "starry-saver device").block_on()?;
        let renderer = SurfaceRenderer::new(
            surface,
            &adapter,
            device,
            queue,
            config.width,
            config.height,
            &config,
        );
        let (width, height) = renderer.size();
        let engine = Engine::new(Config {
            width,
            height,
            ..config.clone()
        });
        Ok(Self {
            config,
            engine,
            renderer,
            last_frame: Instant::now(),
            failed: false,
        })
    }

    fn render_frame(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.25);
        self.last_frame = now;
        let frame_output = self.engine.frame_with_dt(dt, SystemTime::now());
        self.renderer.render(frame_output, || {});
    }

    fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = self.renderer.resize(width, height);
        // Skyline geometry is resolution-dependent: rebuild the engine
        // (same seed) when the size really changes, like the winit shell.
        if (self.engine.width(), self.engine.height()) != (w, h) {
            self.engine = Engine::new(Config {
                width: w,
                height: h,
                ..self.config.clone()
            });
        }
    }
}

fn init_logging() {
    let _ = env_logger::Builder::from_default_env()
        .filter_level(log::LevelFilter::Warn)
        .try_init();
}

/// Run `f`, converting a panic into `None` (logged) so it never unwinds
/// into the screensaver host.
fn guard<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => Some(v),
        Err(_) => {
            log::error!("starry-saver: panic in {what}");
            None
        }
    }
}

// ---------------------------------------------------------------------------
// C FFI
// ---------------------------------------------------------------------------

/// Initialise the renderer for a `CAMetalLayer*` with a UTF-8 TOML options
/// string (may be null for defaults). The physical pixel size always wins
/// over any `width`/`height` in the TOML. Returns null on failure.
#[unsafe(no_mangle)]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn starry_create_with_toml(
    layer: *mut c_void,
    width: u32,
    height: u32,
    toml_ptr: *const c_char,
) -> *mut c_void {
    init_logging();
    if layer.is_null() {
        log::error!("starry_create_with_toml: null CAMetalLayer pointer");
        return std::ptr::null_mut();
    }
    let created = guard("starry_create_with_toml", || {
        let toml_str = if toml_ptr.is_null() {
            ""
        } else {
            // SAFETY: Swift passes a NUL-terminated string valid for the call.
            unsafe { CStr::from_ptr(toml_ptr) }.to_str().unwrap_or("")
        };
        let config = load_config_from_toml_str(toml_str, width, height);
        SaverState::new(layer, config)
    });
    match created {
        Some(Ok(state)) => Box::into_raw(Box::new(state)).cast(),
        Some(Err(e)) => {
            log::error!("starry_create_with_toml: GPU setup failed: {e}");
            std::ptr::null_mut()
        }
        None => std::ptr::null_mut(),
    }
}

/// Render one frame. Called from `ScreenSaverView -animateOneFrame`.
#[unsafe(no_mangle)]
pub extern "C" fn starry_frame(handle: *mut c_void) {
    // SAFETY: non-null handles come from `starry_create_with_toml` and are
    // only used from the view's thread until `starry_destroy`.
    let Some(state) = (unsafe { handle.cast::<SaverState>().as_mut() }) else {
        return;
    };
    if state.failed {
        return;
    }
    if guard("starry_frame", || state.render_frame()).is_none() {
        state.failed = true;
    }
}

/// Notify the renderer of a view resize (physical pixels).
#[unsafe(no_mangle)]
pub extern "C" fn starry_resize(handle: *mut c_void, width: u32, height: u32) {
    // SAFETY: as for `starry_frame`.
    let Some(state) = (unsafe { handle.cast::<SaverState>().as_mut() }) else {
        return;
    };
    if state.failed {
        return;
    }
    if guard("starry_resize", || state.resize(width, height)).is_none() {
        state.failed = true;
    }
}

/// Tear down the renderer. Called from `ScreenSaverView -stopAnimation`.
#[unsafe(no_mangle)]
pub extern "C" fn starry_destroy(handle: *mut c_void) {
    if handle.is_null() {
        return;
    }
    // SAFETY: the handle came from `Box::into_raw` and is destroyed once.
    let state = unsafe { Box::from_raw(handle.cast::<SaverState>()) };
    let _ = guard("starry_destroy", move || drop(state));
}
