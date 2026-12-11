//! Rendering to an on-screen surface: surface configuration, resize, and
//! frame acquire/present around [`GpuPipelines`]. Shared by the winit shell
//! (`starry-app`) and the macOS `.saver` (`starry-saver`), which differ only
//! in where the `wgpu::Surface` comes from.

use crate::config::Config;
use crate::engine::FrameOutput;
use crate::gpu::GpuPipelines;

pub struct SurfaceRenderer {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipelines: GpuPipelines,
}

impl SurfaceRenderer {
    /// Configure `surface` and build the render pipelines for it.
    /// `device`/`queue` may be clones shared with other surfaces.
    pub fn new(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        app_config: &Config,
    ) -> Self {
        let caps = surface.get_capabilities(adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .unwrap_or(caps.formats[0]);
        let (width, height) = clamp_size(&device, width, height);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
                wgpu::PresentMode::Fifo
            } else {
                caps.present_modes[0]
            },
            // The sky is fully opaque. Asking for Opaque matters on macOS:
            // a PreMultiplied CAMetalLayer inside the screensaver host
            // blends with whatever is beneath it.
            alpha_mode: if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
                wgpu::CompositeAlphaMode::Opaque
            } else {
                caps.alpha_modes[0]
            },
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        let pipelines = GpuPipelines::new(device, queue, format, width, height, app_config);
        Self {
            surface,
            config,
            pipelines,
        }
    }

    /// Current surface size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Resize the surface and internal render targets. Returns the size
    /// actually applied (clamped to the device's texture limit) so callers
    /// can keep their `Engine` in sync. Zero sizes (minimised) are ignored.
    pub fn resize(&mut self, width: u32, height: u32) -> (u32, u32) {
        if width == 0 || height == 0 {
            return self.size();
        }
        let (w, h) = clamp_size(self.pipelines.device(), width, height);
        if (w, h) != self.size() {
            self.config.width = w;
            self.config.height = h;
            self.surface
                .configure(self.pipelines.device(), &self.config);
            self.pipelines.resize(w, h);
        }
        (w, h)
    }

    /// Render one frame and present it. `pre_present` runs just before
    /// presenting (winit wants `Window::pre_present_notify` there).
    /// Frames the surface can't provide right now are skipped.
    pub fn render(&mut self, frame_output: FrameOutput<'_>, pre_present: impl FnOnce()) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => t,
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                self.surface
                    .configure(self.pipelines.device(), &self.config);
                t
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface
                    .configure(self.pipelines.device(), &self.config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                log::warn!("surface validation error; skipping frame");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.pipelines.render_to_view(&view, frame_output);
        pre_present();
        frame.present();
    }
}

fn clamp_size(device: &wgpu::Device, width: u32, height: u32) -> (u32, u32) {
    let max = device.limits().max_texture_dimension_2d;
    let (w, h) = (width.clamp(1, max), height.clamp(1, max));
    if (w, h) != (width.max(1), height.max(1)) {
        log::warn!("clamping surface {width}x{height} to {w}x{h} (max texture size {max})");
    }
    (w, h)
}
