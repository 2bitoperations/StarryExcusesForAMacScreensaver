//! Windowed adapter on top of `starry_core::surface::SurfaceRenderer`.
//!
//! [`GpuContext`] is created once, from the first window, and holds the
//! wgpu instance + adapter + device. Every window (one per monitor in
//! fullscreen-saver mode) then gets its own surface and render targets but
//! shares that single device.

use std::sync::Arc;

use pollster::FutureExt as _;
use starry_core::config::Config;
use starry_core::engine::FrameOutput;
use starry_core::gpu::{request_adapter, request_device};
use starry_core::surface::SurfaceRenderer;
use winit::{dpi::PhysicalSize, window::Window};

pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl GpuContext {
    /// Pick an adapter that can present to `first_window` and create the
    /// shared device. Returns the window's surface too, since the adapter
    /// choice needed it.
    pub fn new(
        first_window: Arc<Window>,
    ) -> Result<(Self, wgpu::Surface<'static>), Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(first_window)?;
        let adapter = request_adapter(
            &instance,
            wgpu::PowerPreference::HighPerformance,
            Some(&surface),
        )
        .block_on()?;
        let (device, queue) = request_device(&adapter, "starry-app device").block_on()?;
        Ok((
            Self {
                instance,
                adapter,
                device,
                queue,
            },
            surface,
        ))
    }

    pub fn create_surface(
        &self,
        window: Arc<Window>,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        self.instance.create_surface(window)
    }
}

pub struct WindowedGpu {
    renderer: SurfaceRenderer,
    window: Arc<Window>,
}

impl WindowedGpu {
    pub fn new(
        ctx: &GpuContext,
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        app_config: &Config,
    ) -> Self {
        if !ctx.adapter.is_surface_supported(&surface) {
            log::warn!("shared adapter may not support this window's surface");
        }
        let size = window.inner_size();
        let renderer = SurfaceRenderer::new(
            surface,
            &ctx.adapter,
            ctx.device.clone(),
            ctx.queue.clone(),
            size.width,
            size.height,
            app_config,
        );
        Self { renderer, window }
    }

    /// Current surface size (after any clamping).
    pub fn size(&self) -> PhysicalSize<u32> {
        let (w, h) = self.renderer.size();
        PhysicalSize::new(w, h)
    }

    /// Resize the surface and render targets; returns the size actually
    /// applied so the caller can keep its `Engine` dimensions in sync.
    pub fn resize(&mut self, new_size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        let (w, h) = self.renderer.resize(new_size.width, new_size.height);
        PhysicalSize::new(w, h)
    }

    pub fn render(&mut self, frame_output: FrameOutput<'_>) {
        let window = &self.window;
        self.renderer
            .render(frame_output, || window.pre_present_notify());
    }
}
