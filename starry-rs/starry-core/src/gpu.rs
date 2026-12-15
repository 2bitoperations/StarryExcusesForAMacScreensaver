//! Owns the wgpu device/queue and orchestrates the rendering layers each
//! frame. Window-agnostic: the windowed shell (`starry-app`) wraps this in
//! a swapchain adapter, but the same pipeline could just as easily drive
//! an offscreen texture for tests or a future video-capture mode.
//!
//! - **Skyline** (persist-and-wipe): one full-size texture (`skyline_tex`)
//!   that accumulates sprites across frames until the engine fires
//!   `clear_skyline`, at which point its `LoadOp` becomes `Clear` for a
//!   one-frame wipe. Single sprite pipeline in `Over` blend mode. New
//!   sprites are batched and written every `SKYLINE_FLUSH_INTERVAL_S`
//!   rather than every frame: each write is a full-texture load+store on
//!   a tile-based GPU (~1 ms at 6K), and stars popping in 0.1 s late
//!   is invisible.
//!
//! - **Flasher** (`Over` blend), **satellites** and **shooting stars**
//!   (`Additive` blend) are decaying layers. Their fading history is kept
//!   on the CPU as a sprite list (`trail.rs`) and drawn straight into the
//!   final pass, so they need no textures and no fullscreen passes. Each
//!   is optional and allocates nothing when disabled.
//!
//! Per-frame encode order (matches `StarryMetalRenderer.swift` —
//! base → flasher → satellites → shooting → planets → planet-moons → moon):
//!   1. Skyline sprite pass → `skyline_tex` (only on flush/clear frames)
//!   2. Final pass on the caller's target view: clear to `CLEAR_COLOR`,
//!      composite `skyline_tex`, then draw flasher, satellites, shooting,
//!      planets, planet-moons, moon and the debug overlay.

use crate::composite::CompositeRenderer;
use crate::config::{CLEAR_COLOR, Config, LAYER_WIPE_COLOR, SPRITE_CAPACITY};
use crate::debug_overlay::{DebugInstance, DebugOverlayRenderer, layout_instances};
use crate::engine::{FrameOutput, LayerFrame};
use crate::gpu_timing::PassTimer;
use crate::moon_renderer::MoonRenderer;
use crate::planet_renderer::PlanetRenderer;
use crate::sprite::{BlendMode, SpriteInstance, SpriteRenderer};
use crate::trail::{Trail, TrailMode};

/// How often batched skyline sprites are written to `skyline_tex`.
const SKYLINE_FLUSH_INTERVAL_S: f64 = 0.1;

/// One decaying layer: its CPU-side history and the sprite pipeline that
/// draws it into the final pass.
struct TrailLayer {
    trail: Trail,
    sprites: SpriteRenderer,
}

impl TrailLayer {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        capacity: u64,
        blend: BlendMode,
        mode: TrailMode,
    ) -> Self {
        let sprites = SpriteRenderer::new(device, format, capacity, blend);
        sprites.set_viewport(queue, size.0 as f32, size.1 as f32);
        Self {
            trail: Trail::new(mode),
            sprites,
        }
    }

    /// Fade the history, add this frame's sprites, and upload the result.
    fn stage(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &LayerFrame<'_>) {
        let live = self.trail.advance(frame.keep_factor, frame.sprites);
        self.sprites.set_instances(device, queue, live);
    }

    fn resize(&mut self, queue: &wgpu::Queue, width: u32, height: u32) {
        // The engine is rebuilt on resize, so old positions are meaningless.
        self.trail.clear();
        self.sprites
            .set_viewport(queue, width as f32, height as f32);
    }

    fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.trail.sprites().is_empty() {
            self.sprites.draw(pass);
        }
    }
}

/// Window-agnostic GPU state: owns the device/queue plus every persistent
/// pipeline, texture, and renderer needed to draw a `FrameOutput`. The
/// caller supplies the target texture view on each `render_to_view` call,
/// which is what lets the same struct power both the windowed shell
/// (swapchain view per frame) and any future test/offscreen path.
pub struct GpuPipelines {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    skyline_sprites: SpriteRenderer,
    skyline_tex: wgpu::Texture,
    skyline_view: wgpu::TextureView,
    /// Skyline sprites emitted since the last write to `skyline_tex`.
    skyline_pending: Vec<SpriteInstance>,
    /// Simulated seconds since the last skyline flush.
    skyline_pending_s: f64,
    /// Flasher beacon. `Some` iff `config.flasher_period_s > 0.0`. Uses
    /// `Over` and replaces its history on every ON frame, so the beacon
    /// snaps to full intensity and then fades during the OFF half.
    flasher: Option<TrailLayer>,
    satellites: Option<TrailLayer>,
    shooting: Option<TrailLayer>,
    composite: CompositeRenderer,
    /// Moon renderer. `Some` iff `config.moon_enabled` at construction.
    /// Drawn inside the final pass after the other layers, so it
    /// sits on top of everything else in the final image.
    moon: Option<MoonRenderer>,
    /// Planet renderer. `Some` iff `config.planets_enabled` at construction.
    /// Drawn inside the final pass between the trail layers and the
    /// moon — planets sit above skyline/satellite/shooting layers but below
    /// the moon (Swift draw order: planets → planet-moons → moon).
    planets: Option<PlanetRenderer>,
    /// Planet-moon sprite renderer (Galilean moons + Titan). `Some` iff
    /// `config.planet_moons_enabled` at construction. Drawn inside the
    /// final pass between `planets` and `moon` — Swift parity. Capacity
    /// 5: max concurrent sprites = 4 Galileans + Titan when both Jupiter and
    /// Saturn are visible above the horizon. `BlendMode::Over` matches
    /// Swift's `spriteOver` pipeline.
    planet_moons: Option<SpriteRenderer>,
    /// Debug overlay renderer (FPS/CPU stats + build commit). `Some` iff
    /// `config.debug_overlay_enabled` at construction. Drawn inside the
    /// final pass *after* the moon so the overlay text sits on top of
    /// everything. Owns its own atlas texture + procedural 5×7 glyph font
    /// + grow-on-demand instance buffer.
    debug_overlay: Option<DebugOverlayRenderer>,
    /// Reusable scratch buffer for debug-overlay glyph instances. Cleared
    /// and refilled each frame by `layout_instances`; avoids a per-frame
    /// heap allocation for the returned `Vec<DebugInstance>`.
    debug_instance_buf: Vec<DebugInstance>,
    /// Pre-built composite bind group for the skyline layer; rebuilt on
    /// resize.
    comp_bg_skyline: wgpu::BindGroup,
    /// Per-pass GPU timing. Only the bench turns this on (see
    /// `enable_pass_timing`); `None` costs nothing.
    timer: Option<PassTimer>,
}

impl GpuPipelines {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        app_config: &Config,
    ) -> Self {
        let size = (width, height);
        let (skyline_tex, skyline_view) =
            create_layer_target(&device, width, height, format, "skyline");

        let skyline_sprites =
            SpriteRenderer::new(&device, format, SPRITE_CAPACITY, BlendMode::Over);
        skyline_sprites.set_viewport(&queue, width as f32, height as f32);

        let composite = CompositeRenderer::new(&device, format);
        let comp_bg_skyline = composite.create_bind_group_for_view(&device, &skyline_view);

        let satellites = app_config.satellites_enabled.then(|| {
            TrailLayer::new(
                &device,
                &queue,
                format,
                size,
                SPRITE_CAPACITY,
                BlendMode::Additive,
                TrailMode::Accumulate,
            )
        });

        let shooting = app_config.shooting_stars_enabled.then(|| {
            TrailLayer::new(
                &device,
                &queue,
                format,
                size,
                SPRITE_CAPACITY,
                BlendMode::Additive,
                TrailMode::Accumulate,
            )
        });

        let flasher = (app_config.flasher_period_s > 0.0).then(|| {
            TrailLayer::new(
                &device,
                &queue,
                format,
                size,
                1,
                BlendMode::Over,
                TrailMode::Replace,
            )
        });

        let moon = app_config.moon_enabled.then(|| {
            MoonRenderer::new(
                &device,
                &queue,
                format,
                width,
                app_config.moon_diameter_percent,
            )
        });

        let planets = app_config
            .planets_enabled
            .then(|| PlanetRenderer::new(&device, format));

        let planet_moons = app_config.planet_moons_enabled.then(|| {
            let r = SpriteRenderer::new(&device, format, 5, BlendMode::Over);
            r.set_viewport(&queue, width as f32, height as f32);
            r
        });

        let debug_overlay = app_config
            .debug_overlay_enabled
            .then(|| DebugOverlayRenderer::new(&device, &queue, format, width, height));

        Self {
            device,
            queue,
            format,
            width,
            height,
            skyline_sprites,
            skyline_tex,
            skyline_view,
            skyline_pending: Vec::new(),
            skyline_pending_s: 0.0,
            flasher,
            satellites,
            shooting,
            composite,
            moon,
            planets,
            planet_moons,
            debug_overlay,
            debug_instance_buf: Vec::with_capacity(128),
            comp_bg_skyline,
            timer: None,
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Record GPU time per render pass from now on, if the device was
    /// created with `Features::TIMESTAMP_QUERY`. Returns whether it is on.
    pub fn enable_pass_timing(&mut self) -> bool {
        self.timer = PassTimer::new(&self.device, &self.queue);
        self.timer.is_some()
    }

    /// Wait for the last frame's pass timings and add them to the totals.
    /// No-op unless `enable_pass_timing` succeeded.
    pub fn collect_pass_timing(&mut self) {
        if let Some(t) = self.timer.as_mut() {
            t.collect(&self.device);
        }
    }

    /// Mean GPU time per pass so far, formatted for stdout.
    pub fn pass_timing_report(&self) -> Option<String> {
        self.timer.as_ref().map(PassTimer::report)
    }

    /// Reallocate the skyline texture at the new resolution. The caller is
    /// responsible for any surface/swapchain reconfiguration that lives
    /// outside this struct (the windowed shell does this in `WindowedGpu`).
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.width = width;
        self.height = height;

        self.skyline_sprites
            .set_viewport(&self.queue, width as f32, height as f32);

        let (tex, view) = create_layer_target(&self.device, width, height, self.format, "skyline");
        self.skyline_tex = tex;
        self.skyline_view = view;
        self.comp_bg_skyline = self
            .composite
            .create_bind_group_for_view(&self.device, &self.skyline_view);
        self.skyline_pending.clear();
        self.skyline_pending_s = 0.0;

        for layer in [&mut self.satellites, &mut self.shooting, &mut self.flasher]
            .into_iter()
            .flatten()
        {
            layer.resize(&self.queue, width, height);
        }
        if let Some(m) = self.moon.as_mut() {
            m.resize(&self.device, &self.queue, width);
        }
        if let Some(r) = self.planet_moons.as_ref() {
            r.set_viewport(&self.queue, width as f32, height as f32);
        }
        if let Some(r) = self.debug_overlay.as_ref() {
            r.set_viewport(&self.queue, width, height);
        }
    }

    /// Encode the frame into the caller's target texture view and submit.
    /// The view must be in `format()` and at least `(width, height)` in
    /// size; the caller owns acquiring it (swapchain `get_current_texture`
    /// for windowed, render-attachment alloc for offscreen) and
    /// presenting/reading it back afterward.
    pub fn render_to_view(
        &mut self,
        target_view: &wgpu::TextureView,
        frame_output: FrameOutput<'_>,
    ) {
        // ---- Skyline batching. A wipe discards sprites batched before it
        // (they belonged to the cycle being wiped, as before), then this
        // frame's sprites start the new cycle.
        if frame_output.clear_skyline {
            self.skyline_pending.clear();
        }
        self.skyline_pending
            .extend_from_slice(frame_output.skyline_sprites);
        self.skyline_pending_s += frame_output.dt;
        let flush_skyline = frame_output.clear_skyline
            || (!self.skyline_pending.is_empty()
                && self.skyline_pending_s >= SKYLINE_FLUSH_INTERVAL_S);

        // Stage all sprite uploads up front. set_instances writes the buffer
        // via queue.write_buffer (FIFO), so doing them before encoding any
        // render passes guarantees each pipeline sees its own data.
        if flush_skyline {
            self.skyline_sprites
                .set_instances(&self.device, &self.queue, &self.skyline_pending);
        }

        // Trail renderer ↔ frame_output layer presence is paired at init
        // time (same enabled flag drives both).
        for (layer, frame) in [
            (self.flasher.as_mut(), frame_output.flasher.as_ref()),
            (self.satellites.as_mut(), frame_output.satellites.as_ref()),
            (self.shooting.as_mut(), frame_output.shooting.as_ref()),
        ] {
            if let (Some(layer), Some(frame)) = (layer, frame) {
                layer.stage(&self.device, &self.queue, frame);
            }
        }

        if let Some(r) = self.planet_moons.as_mut() {
            r.set_instances(&self.device, &self.queue, frame_output.planet_moons);
        }

        // Stage debug-overlay glyph instances (same write-buffer-before-encode
        // pattern as the sprite renderers above). Skips entirely when either
        // the renderer is disabled or the engine had nothing to report.
        if let (Some(r), Some(frame)) = (
            self.debug_overlay.as_mut(),
            frame_output.debug_overlay.as_ref(),
        ) {
            layout_instances(
                frame,
                self.width as f32,
                self.height as f32,
                &mut self.debug_instance_buf,
            );
            r.set_instances(&self.device, &self.queue, &self.debug_instance_buf);
        }

        // Pre-stage planet GPU resources: ensure_planet rebuilds the per-slot
        // texture + mip chain when the diameter changes (engine init, window
        // resize). Done before encoder creation so all queue.write_texture
        // calls are staged linearly, mirroring the sprite-buffer staging.
        if let Some(pr) = self.planets.as_mut() {
            for (identity, params) in frame_output.planets {
                let diameter = ((params.radius_px as u32) * 2).max(1);
                pr.ensure_planet(&self.device, &self.queue, *identity, diameter);
            }
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("starry-rs frame encoder"),
            });
        if let Some(t) = self.timer.as_mut() {
            t.begin_frame();
        }

        // ---- 1: Skyline sprite pass (persist-and-wipe), flush frames only.
        if flush_skyline {
            let skyline_load = if frame_output.clear_skyline {
                wgpu::LoadOp::Clear(LAYER_WIPE_COLOR)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("skyline sprite pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.skyline_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: skyline_load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: self
                    .timer
                    .as_mut()
                    .and_then(|t| t.slot("skyline sprite pass")),
                ..Default::default()
            });
            self.skyline_sprites.draw(&mut pass);
            drop(pass);
            self.skyline_pending.clear();
            self.skyline_pending_s = 0.0;
        }

        // ---- 2: Final pass. Z-order matches Swift's StarryMetalRenderer:
        // skyline, flasher, satellites, shooting, planets, planet-moons,
        // moon, then the debug overlay on top.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("final pass -> target"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: self.timer.as_mut().and_then(|t| t.slot("final pass")),
                ..Default::default()
            });
            self.composite.draw_all(&mut pass, &[&self.comp_bg_skyline]);

            for layer in [&self.flasher, &self.satellites, &self.shooting]
                .into_iter()
                .flatten()
            {
                layer.draw(&mut pass);
            }

            if let Some(pr) = self.planets.as_ref()
                && !frame_output.planets.is_empty()
            {
                pr.draw(
                    &self.queue,
                    &mut pass,
                    frame_output.planets,
                    self.width as f32,
                    self.height as f32,
                );
            }

            if let Some(r) = self.planet_moons.as_ref() {
                r.draw(&mut pass);
            }

            if let (Some(m), Some(p)) = (self.moon.as_ref(), frame_output.moon.as_ref()) {
                m.draw(
                    &self.queue,
                    &mut pass,
                    p,
                    self.width as f32,
                    self.height as f32,
                );
            }

            // Debug overlay draws last so glyph text sits on top of every
            // other layer including the moon. Both halves of the pair must be
            // Some for a draw to happen — engine + GPU are gated on the same
            // config flag so in practice they always agree.
            if let (Some(r), Some(_)) = (
                self.debug_overlay.as_ref(),
                frame_output.debug_overlay.as_ref(),
            ) {
                r.draw(&mut pass);
            }
        }

        if let Some(t) = self.timer.as_ref() {
            t.end_frame(&mut encoder);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
    }
}

fn create_layer_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Request an adapter. `compatible_surface` must be given when rendering
/// to a window; offscreen callers pass `None`.
pub async fn request_adapter(
    instance: &wgpu::Instance,
    power_preference: wgpu::PowerPreference,
    compatible_surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, wgpu::RequestAdapterError> {
    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface,
            force_fallback_adapter: false,
        })
        .await
}

/// Create the device every renderer uses: downlevel-compatible limits,
/// except texture sizes go up to whatever the adapter supports (plain
/// `downlevel_defaults()` caps textures at 2048 px, which breaks on
/// larger displays and in headless/bench runs above that size).
///
/// `Device` and `Queue` are cheap handles; clone them to share one device
/// between several surfaces (e.g. one window per monitor).
pub async fn request_device(
    adapter: &wgpu::Adapter,
    label: &str,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    request_device_with_features(adapter, label, wgpu::Features::empty()).await
}

/// [`request_device`], plus whichever of `optional_features` the adapter
/// supports (the bench asks for `TIMESTAMP_QUERY` this way).
pub async fn request_device_with_features(
    adapter: &wgpu::Adapter,
    label: &str,
    optional_features: wgpu::Features,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    let info = adapter.get_info();
    log::info!(
        "wgpu adapter: {} (backend={:?}, type={:?})",
        info.name,
        info.backend,
        info.device_type
    );
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some(label),
            required_features: adapter.features() & optional_features,
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
}
