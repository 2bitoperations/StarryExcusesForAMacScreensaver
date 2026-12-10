//! `starry-lock-feed` — renders the sky offscreen and hands frames to the
//! GNOME Shell lock-screen extension (`packaging/gnome-extension/`).
//!
//! Why a separate process: GNOME Shell owns the lock screen and won't host a
//! foreign window there, so the extension shows our frames in an
//! `St.ImageContent` instead. The shell stays in charge of authentication;
//! if this process dies, the lock screen just shows a plain background.
//!
//! Usage: `starry-lock-feed <width> <height> [fps]`
//!
//! Protocol — frames travel through a shared tmpfs file, not the pipe,
//! because pushing megabytes per frame through a pipe into GJS cost
//! gnome-shell ~30% of a core in copies alone:
//!   1. We create `<dir>/starry-lock-feed-<pid>.rgba` (`dir` =
//!      `$XDG_RUNTIME_DIR`, per-user tmpfs) sized `stride * height`, and
//!      print one header line on stdout:
//!      `STARRY2 <width> <height> <stride> <path>\n`.
//!      The consumer memory-maps the file once.
//!   2. Per frame: we write sRGB RGBA8 pixels (top row first, `stride` =
//!      wgpu's 256-byte-aligned row pitch) into the file, print `F\n`, then
//!      block until the consumer writes one line to our stdin, meaning it
//!      has finished uploading. That lockstep is what prevents tearing.
//!   3. After the first ack the file is unlinked (the mapping survives), so
//!      nothing is left behind even if either side is killed.
//!
//! Exits cleanly when stdin or stdout closes.

use std::error::Error;
use std::fs::File;
use std::io::{BufRead, ErrorKind, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use pollster::FutureExt as _;
use starry_app::saver::saver_config;
use starry_core::engine::Engine;
use starry_core::gpu::GpuPipelines;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEFAULT_FPS: f64 = 30.0;

/// Backend to try first. This tool is bottlenecked on reading each frame
/// back to the CPU, and on Linux the GL backend is far faster at that:
/// on an Apple M1 under Asahi (Honeykrisp), reading a mapped Vulkan buffer
/// ran at ~250 MB/s (GPU-written memory is effectively uncached there), so
/// 2560×1600 managed 14 fps on Vulkan vs. a steady 30 fps on GL, whose
/// driver does the readback into ordinary cached memory. `WGPU_BACKEND`
/// still overrides this.
const PREFERRED_BACKENDS: wgpu::Backends = if cfg!(target_os = "linux") {
    wgpu::Backends::GL
} else {
    wgpu::Backends::PRIMARY
};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    match run() {
        Ok(()) => {}
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == ErrorKind::BrokenPipe) => {}
        Err(e) => {
            log::error!("starry-lock-feed: {e}");
            std::process::exit(1);
        }
    }
}

fn parse_args() -> Result<(u32, u32, f64), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: starry-lock-feed <width> <height> [fps]";
    let width: u32 = args.first().ok_or(usage)?.parse()?;
    let height: u32 = args.get(1).ok_or(usage)?.parse()?;
    let fps: f64 = match args.get(2) {
        Some(s) => s.parse()?,
        None => DEFAULT_FPS,
    };
    if width == 0 || height == 0 || !(1.0..=240.0).contains(&fps) {
        return Err(usage.into());
    }
    Ok((width, height, fps))
}

fn request_adapter(backends: wgpu::Backends) -> Result<wgpu::Adapter, wgpu::RequestAdapterError> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc.with_env());
    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            // The machine is idle behind a lock screen; don't wake a dGPU.
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .block_on()
}

/// The shared frame file; unlinked on drop if still present.
struct FrameFile {
    path: PathBuf,
    file: File,
    linked: bool,
}

impl FrameFile {
    fn create(len: u64) -> std::io::Result<Self> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!("starry-lock-feed-{}.rgba", std::process::id()));
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.set_len(len)?;
        Ok(Self {
            path,
            file,
            linked: true,
        })
    }

    fn write_frame(&self, bytes: &[u8]) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::write_all_at(&self.file, bytes, 0)
        }
        #[cfg(not(unix))]
        {
            use std::io::{Seek, SeekFrom};
            let mut f = &self.file;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(bytes)
        }
    }

    fn unlink(&mut self) {
        if std::mem::take(&mut self.linked) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Drop for FrameFile {
    fn drop(&mut self) {
        self.unlink();
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let (width, height, fps) = parse_args()?;
    let mut config = saver_config()?;
    config.width = width;
    config.height = height;

    let adapter = match request_adapter(PREFERRED_BACKENDS) {
        Ok(a) => a,
        Err(e) => {
            log::info!("no {PREFERRED_BACKENDS:?} adapter ({e}); trying all backends");
            request_adapter(wgpu::Backends::all())?
        }
    };
    let info = adapter.get_info();
    log::info!(
        "adapter: {} (backend={:?}, type={:?})",
        info.name,
        info.backend,
        info.device_type
    );
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("starry-lock-feed device"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .block_on()?;

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lock-feed target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let stride = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let frame_len = u64::from(stride) * u64::from(height);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lock-feed readback"),
        size: frame_len,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let mut engine = Engine::new(config.clone());
    let mut pipelines = GpuPipelines::new(device, queue, FORMAT, width, height, &config);

    let mut frame_file = FrameFile::create(frame_len)?;
    let mut out = std::io::stdout().lock();
    let mut acks = std::io::stdin().lock();
    let mut ack = String::new();
    writeln!(
        out,
        "STARRY2 {width} {height} {stride} {}",
        frame_file.path.display()
    )?;
    out.flush()?;

    let frame_period = Duration::from_secs_f64(1.0 / fps);
    let mut next_tick = Instant::now();
    let mut stats = Stats::default();
    loop {
        let t0 = Instant::now();
        let frame_output = engine.frame(SystemTime::now());
        pipelines.render_to_view(&view, frame_output);

        let mut encoder =
            pipelines
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("lock-feed copy"),
                });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            target.size(),
        );
        pipelines.queue().submit(std::iter::once(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        pipelines
            .device()
            .poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let t1 = Instant::now();
        let write_result = frame_file.write_frame(&slice.get_mapped_range());
        readback.unmap();
        write_result?;
        let t2 = Instant::now();

        // Hand the frame over and wait until the consumer is done with it.
        out.write_all(b"F\n")?;
        out.flush()?;
        ack.clear();
        if acks.read_line(&mut ack)? == 0 {
            return Ok(()); // consumer went away
        }
        frame_file.unlink(); // it has the file mapped by now
        stats.record(t1 - t0, t2 - t1, t2.elapsed());

        next_tick += frame_period;
        let now = Instant::now();
        if next_tick > now {
            std::thread::sleep(next_tick - now);
        } else {
            // Fell behind (slow consumer or GPU): don't try to catch up.
            next_tick = now;
        }
    }
}

/// Per-phase timing, logged at debug level every 5 s
/// (`RUST_LOG=starry_lock_feed=debug`).
#[derive(Default)]
struct Stats {
    frames: u32,
    gpu: Duration,
    write: Duration,
    handoff: Duration,
    since: Option<Instant>,
}

impl Stats {
    fn record(&mut self, gpu: Duration, write: Duration, handoff: Duration) {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.frames += 1;
        self.gpu += gpu;
        self.write += write;
        self.handoff += handoff;
        let elapsed = since.elapsed();
        if elapsed >= Duration::from_secs(5) {
            let n = f64::from(self.frames);
            let ms = |d: Duration| d.as_secs_f64() * 1000.0 / n;
            log::debug!(
                "{:.1} fps; per frame: render+readback {:.1} ms, write {:.1} ms, handoff {:.1} ms",
                n / elapsed.as_secs_f64(),
                ms(self.gpu),
                ms(self.write),
                ms(self.handoff)
            );
            *self = Self::default();
        }
    }
}
