# starry-rs

A cross-platform Rust + [wgpu](https://wgpu.rs) port of `StarryExcuseForAMacScreensaver`.

## Why this exists

This Rust + wgpu engine is the whole product: it replaced the original Swift/Metal
macOS screensaver (removed once the port reached feature parity) and targets macOS
(Metal), Linux (GL/Vulkan), and Windows (D3D12/Vulkan) from one codebase.

## Status

Working on the **Rust port roadmap**:

- [x] **Phase 0** — winit window + wgpu device + clear color (foundation)
- [x] **Phase 1** — sprite pipeline (random dots as star stand-ins) + headless `--dump-png` mode
- [x] **Phase 2** — port `Buildings`, `Skyline`, `SkylineCoreRenderer` (stars, buildings, window lights, flasher) + persistent skyline-layer FBO + composite pass (Swift parity)
- [x] **Phase 3** — ping-pong textures + decay pipeline + shooting stars + satellites
- [x] **Phase 3.5** — workspace split into `starry-core` (lib) + `starry-app` (bin)
- [x] **Phase 4** — procedural moon texture + moon shader (phase + traversal)
- [x] **Phase 5a** — round planets + Keplerian ephemeris (7 of 8 planets — Mercury, Venus, Mars, Jupiter, Uranus, Neptune, Pluto) + procedural textures with mipmaps + planet pipeline (single shader, per-planet UBO)
- [x] **Phase 5a (follow-up)** — subtractive eps in decay shader to escape sRGB-8 quantization fixed point (shooting-star residue fix)
- [x] **Phase 5b** — Saturn body + geometric ring rendering (Schlyter ring-tilt math, 7-zone shader branch in shared `planet.wgsl`, 3 ring styles)
- [x] **Phase 5c** — planet moon-dots (Galilean: Io / Europa / Ganymede / Callisto + Saturn's Titan) → **feature parity with Swift build achieved**
- [x] **Phase 6a** — TOML config loader (defaults < TOML < explicit CLI; `--config <path>`, auto-discovery, `deny_unknown_fields`)
- [x] **Phase 6c** — deterministic seed mode (`--time-mode {realtime|deterministic|frozen}` + `--fixed-dt` + `--time-anchor`; `frame_count`-driven wall clock, MAX_DT clamp skipped in det mode)
- [x] **Phase 6b** — debug overlay (FPS counter + CPU usage + build commit via procedural 5×7 bitmap font; `--debug-overlay-enabled`, default off; per-OS CPU% via Mach `task_info` / `/proc/self/stat` / `GetProcessTimes`) → **v0.1 — Rust port now feature-complete vs. shipping Swift macOS build**
- [x] **Phase 6d** — benchmark harness (`--bench-frames N` + `--bench-tag`; surfaceless `GpuPipelines::render_to_view` loop, 1 warmup + N timed frames each waiting on `device.poll(wait_indefinitely())`; nearest-rank mean/p50/p95/p99/max + cpu/frame stats appended to [`bench-results.md`](./bench-results.md)). Kicks off a measure-then-fix CPU-efficiency campaign; baselines captured at HEAD `0472ae2`. Surfaceless caveat: winit `Poll`→`Wait` busy-spin fixes and explicit `present_mode: Fifo` gains can only be measured via the windowed debug overlay (Phase 6b dogfood).

- [x] **Phase 7a** — macOS `.saver` bundle (`starry-saver` cdylib + Swift `ScreenSaverView` + options panel in `starry-saver-osx/`)
- [x] **Phase 7b** — Windows `.scr` (`starry-scr`: `/s` fullscreen on every monitor + exit on input, `/p <hwnd>` Settings preview, `/c` opens the TOML config) and per-user install scripts
- [x] **Phase 7c** — GNOME Shell 48 lock-screen sky (`starry-lock-feed` + extension), `.deb` for amd64/arm64, tag-triggered GitHub Releases
- [x] **Phase 7d** — review fixes: config files parsed as clap flags (no hand-kept `PartialConfig`), one shared GPU setup path (`gpu::request_adapter/request_device` + `surface::SurfaceRenderer`), one device shared across monitors, panic-free macOS FFI, random skyline per macOS activation, universal macOS build, Windows icon + version resource

See [Packaging](#packaging) below.

## Build & run

Requires [rustup](https://rustup.rs); the exact toolchain is pinned in `rust-toolchain.toml` and installed automatically (bump it deliberately: edit `channel`, then fmt + clippy + test).

```bash
cargo run            # debug build, fast iteration (uses workspace default-member starry-app)
cargo run --release  # release build, full performance
cargo run -p starry-app  # explicit form — equivalent to the above
```

Closing the window exits the process.

### Headless single-frame render (`--dump-png`)

For visual verification from environments without display access (CI servers, sandboxed shells, remote machines), and as the foundation for future Phase 6 golden-image diff tests:

```bash
cargo run -- --dump-png /tmp/starry.png
```

Renders one simulated frame to an 8-bit RGBA PNG at the requested size and exits. The headless path drives the `Engine` at a fixed `dt = 5.0s` against a seeded RNG (default `--seed 42`), so output is byte-stable across runs for a given `(seed, width, height)` — perfect for committing reference images and diffing later.

### Benchmark (`--bench-frames`)

A surfaceless GPU benchmark harness for measuring CPU+GPU per-frame cost without the noise of a real event loop. Useful as the first step in any CPU-efficiency change (the "measure → fix → measure" loop):

```bash
# 600 frames of release-mode timing, auto-appended to bench-results.md
cargo run --release --manifest-path starry-rs/Cargo.toml -- --bench-frames 600

# Override the auto-tag (default = git short hash + `+dirty` from `git status --porcelain`)
cargo run --release --manifest-path starry-rs/Cargo.toml -- --bench-frames 600 --bench-tag "fix-a-poll-wait"
```

The harness boots the same `GpuPipelines` the windowed shell uses, renders into a single offscreen `Rgba8UnormSrgb` texture, runs 1 warmup frame (discarded — absorbs lazy GPU init / shader compile / page-in skew that otherwise wrecks p99+max), then N timed frames each ending in `device.poll(wgpu::PollType::wait_indefinitely())?` so per-frame deltas reflect GPU completion (not just submission). `CpuSampler::sample_process_cpu_seconds()` is taken pre+post loop for an honest cpu-per-frame number.

Stats are nearest-rank percentile (matches `cargo bench` and `hyperfine`; simpler than linear interp). Output is dual: a stdout summary AND one appended row to [`bench-results.md`](./bench-results.md) (auto-headered on first write; schema `| timestamp | tag | git_hash | frames | size | seed | mean µs | p50 µs | p95 µs | p99 µs | max µs | wall s | cpu s | cpu/frame µs |`).

**Surfaceless caveat**: the harness has no `Surface`, so winit `ControlFlow::Poll`→`Wait` busy-spin fixes (and explicit `present_mode: Fifo`) cannot be observed here. Those have to be measured via the dogfooded Phase 6b debug overlay running against the real winit shell.

### Configuration file (TOML)

A config file is simply more command-line flags: every top-level `key = value` becomes `--key=value`, using the flag name with underscores (`stars_fraction = 0.7` → `--stars-fraction=0.7`; hyphens work too). Precedence is **clap defaults < TOML file < explicit CLI flags**.

Minimal example (`./starry.toml`):

```toml
seed = 12345
shooting_stars_enabled = false
planet_below_horizon_behavior = "random-when-below"   # enum values = the CLI value names
saturn_ring_tilt_angle = -12.5
```

Path discovery:
- `--config <path>` — explicit. If the file is missing, that's a hard error (the flag is a promise).
- the per-user file — `%APPDATA%\starry\config.toml` on Windows, else `$XDG_CONFIG_HOME/starry/config.toml` (or `~/.config/…`). Missing = silent fallthrough.
- `./starry.toml` (current working directory). Missing = silent fallthrough.
- No file found anywhere → built-in defaults.

Because clap does the parsing, a typo'd key or a bad value fails with clap's usual error (e.g. `unexpected argument '--stars-fractoin'`), and every new CLI flag is automatically a valid TOML key — `toml_config.rs` never needs editing.

### CLI flags

`starry-rs` uses `clap` derive for argument parsing. Run `cargo run -- --help` for the full list.

**Core / Phase 2 (skyline):**

| Flag | Default | What |
|---|---:|---|
| `--width <px>` | 1280 | Window / dump width |
| `--height <px>` | 800 | Window / dump height |
| `--dump-png <path>` | — | Headless mode: render one frame to PNG, exit |
| `--config <path>` | — | Explicit TOML config file path (missing file = hard error). Without this flag, auto-discovered at `$XDG_CONFIG_HOME/starry/config.toml` then `./starry.toml` |
| `--seed <u64>` | 42 | RNG seed for skyline geometry + sprite emission |
| `--stars-fraction <0..1>` | 0.5 | Star emission rate as a fraction of the reference max |
| `--lights-fraction <0..1>` | 0.25 | Building-light emission rate fraction |
| `--clear-interval-s <s>` | 120.0 | Seconds between full-canvas wipes |
| `--building-height-pct-max <0..1>` | 0.35 | Tallest building as a fraction of canvas height |
| `--flasher-radius <px>` | 4 | Beacon-light radius on the tallest building |
| `--flasher-period-s <s>` | 2.0 | Beacon on/off period (set to 0 to disable the flasher entirely — no GPU layer allocated, no per-frame emission) |
| `--flasher-decay-half-life-s <s>` | 0.08 | Off-half fade-out half-life: every N seconds the OFF-half intensity halves. 0.08 ≈ snappy LED (90→10% ≈0.25s); ~0.20 ≈ thermal/incandescent (~0.63s). Set to 0 to wipe every frame (square wave) |
| `--building-frequency <0..1>` | 0.033 | Building density along the horizon |

**Phase 3 (shooting stars):**

| Flag | Default | What |
|---|---:|---|
| `--shooting-stars-enabled <bool>` | true | Master enable for the shooting-stars layer (Option-skips texture allocation entirely if false) |
| `--shooting-stars-avg-seconds <s>` | 7.0 | Mean seconds between spawn attempts (per-frame Bernoulli `p = dt/avg`) |
| `--shooting-stars-direction-mode <0..4>` | 0 | 0=Random, 1=LeftToRight, 2=RightToLeft, 3=TopLeftToBottomRight, 4=TopRightToBottomLeft |
| `--shooting-stars-length <px>` | 160 | Base streak length, randomized ±15% per spawn |
| `--shooting-stars-speed <px/s>` | 600 | Streak speed (lifetime = length / speed) |
| `--shooting-stars-thickness <px>` | 2 | Head-sprite size |
| `--shooting-stars-brightness <0..1>` | 0.2 | Streak brightness multiplier |
| `--shooting-stars-trail-half-life-s <s>` | 0.10 | Decay half-life: every N seconds the layer fades to half intensity (0 → wipe transparent every frame) |

**Phase 3 (satellites):**

| Flag | Default | What |
|---|---:|---|
| `--satellites-enabled <bool>` | true | Master enable for the satellites layer |
| `--satellites-avg-spawn-seconds <s>` | 8.0 | Exponential mean for next-spawn timer |
| `--satellites-speed <px/s>` | 100.0 | Travel speed |
| `--satellites-size <px>` | 2 | Point-sprite size |
| `--satellites-brightness <0..1>` | 0.85 | Brightness multiplier |
| `--satellites-trailing <bool>` | true | If false, decay layer is wiped every frame (no streak) |
| `--satellites-trail-half-life-s <s>` | 0.40 | Decay half-life (longer than shooting stars → satellites leave a softer, longer trail) |

**Phase 4 (moon):**

| Flag | Default | What |
|---|---:|---|
| `--moon-enabled <bool>` | true | Master enable for the moon layer (Option-skips texture + sampler + pipeline + bind-group + UBO allocation if false) |
| `--moon-diameter-percent <0.001..0.25>` | `80/3000 ≈ 0.02667` | Moon diameter as a fraction of viewport width |
| `--moon-bright-brightness <0.2..1.2>` | 1.0 | Brightness multiplier for the lit hemisphere |
| `--moon-dark-brightness <0.0..0.9>` | 0.15 | Brightness multiplier for the unlit hemisphere (earthshine) |
| `--moon-traversal-seconds <s>` | 3600.0 | Full left→right traversal duration in seconds |
| `--moon-terminator-mode <0..2>` | 1 | 0=hard step, 1=smooth gradient (default — hard mode produces a strong Mach-band illusion when the moon is large in frame), 2=banded |
| `--moon-terminator-width <0.01..0.30>` | 0.06 | Terminator half-width (fraction of disc, modes 1+2) |
| `--moon-terminator-bands <u32>` | 4 | Discrete brightness band count (mode 2 only) |
| `--moon-phase-override-enabled <bool>` | false | Replace live phase calculation with a slider-driven triangular wave |
| `--moon-phase-override-value <0..1>` | 0.0 | Override phase value (`p ≤ 0.5` waxes up to full at 0.5; `p > 0.5` wanes back to new at 1.0) |
| `--debug-moon-colors <bool>` | false | Render the moon as raw albedo only (no lighting, no terminator) |

**Phase 5a (planets):**

| Flag | Default | What |
|---|---:|---|
| `--planets-enabled <bool>` | true | Master enable for the planet layer (Option-skips pipeline + per-planet texture allocation if false) |
| `--mercury-size <0..0.1>` | 0.000_56 | Mercury diameter as a fraction of viewport width |
| `--venus-size <0..0.1>` | 0.001_39 | Venus diameter (fraction of viewport width) |
| `--mars-size <0..0.1>` | 0.000_784 | Mars diameter |
| `--jupiter-size <0..0.1>` | 0.016 | Jupiter diameter (largest non-Sun body) |
| `--saturn-size <0..0.1>` | 0.013_49 | Saturn body diameter (rings render geometrically — see Phase 5b flags below) |
| `--uranus-size <0..0.1>` | 0.005_84 | Uranus diameter |
| `--neptune-size <0..0.1>` | 0.005_66 | Neptune diameter |
| `--pluto-size <0..0.1>` | 0.000_272 | Pluto diameter (the runt of the litter) |
| `--planet-below-horizon-behavior <hide\|random\|random-when-below>` | random-when-below | What to do with planets below the horizon at `wall_now`: `hide` = fully cull, `random` = always randomize across canvas, `random-when-below` = use Keplerian ephemeris when above horizon, randomize when below |
| `--planet-phase-mode <forced-full\|forced-half\|computed>` | forced-full | Phase override: `forced-full` = fully lit (default, retro look), `forced-half` = always half-lit, `computed` = real astronomical phase from observer-Sun-planet geometry |
| `--planet-terminator-mode <0..2>` | 0 | Terminator style: 0 = hard step, 1 = smooth gradient, 2 = banded (same modes as `--moon-terminator-mode`) |

**Phase 5b (Saturn rings):**

| Flag | Default | What |
|---|---:|---|
| `--saturn-ring-style <smooth\|flat-retro\|chunky-pixel>` | flat-retro | Ring rendering style: `smooth` = continuous brightness across zones, `flat-retro` = 4-color luminance quantization with 2×2 Bayer alpha dither (default — pixel-art screensaver aesthetic), `chunky-pixel` = 16-step radial quantization with checker-pattern alpha dither (chunkiest look) |
| `--saturn-ring-tilt-angle <-27..27>` | (automatic) | Manual override for Saturn's ring-plane tilt in degrees (Schlyter B-formula). Omit (or pass nothing) for the automatic real-world tilt computed from `wall_now`. Pass an explicit value to lock the tilt for cinematic effect — note `0.0` is *edge-on* (rings hidden), not "automatic". |
| `--saturn-ring-rotation-angle <0..360>` | (automatic) | Manual override for Saturn's ring-plane rotation in degrees (celestial-pole position angle). Omit for the automatic value computed from Saturn's RA/Dec; pass an explicit value to fix the orientation. |

**Phase 5c (planet moons — Galilean + Titan):**

| Flag | Default | What |
|---|---:|---|
| `--planet-moons-enabled <bool>` | true | Enable automatic point-sprite emission for the 4 Galilean moons (Io / Europa / Ganymede / Callisto orbiting Jupiter) and Saturn's Titan. Disable to skip engine emission AND the GPU sprite pass entirely (saves a `SpriteRenderer` allocation). |
| `--debug-moon-colors <bool>` | false | Debug-visualisation override (shared with the lunar moon's raw-albedo mode from Phase 4). When `true`: per-moon hue distinction at α = 1.0 — Io = red, Europa = green, Ganymede = blue, Callisto = cyan, Titan = yellow — handy for verifying which dot is which. When `false`: white at α = 0.78 (default Swift look). |
| `--jupiter-moon-scale <f64>` | 1.0 | Per-group multiplier on the Galilean moon sprite size before the `[1.0, 3.0]` clamp. Reasonable range `0.5..=4.0`; outside that it's mostly useful for stress tests. No Swift counterpart — Rust-only knob. |
| `--saturn-moon-scale <f64>` | 1.0 | Per-group multiplier on Titan's sprite size before the `[1.0, 3.0]` clamp. Same defaults / range as `--jupiter-moon-scale`. No Swift counterpart — Rust-only knob. |

**Phase 6c (time mode):**

| Flag | Default | What |
|---|---:|---|
| `--time-mode <realtime\|deterministic\|frozen>` | realtime | Clock source for `wall_now` (drives moon phase, planet ephemerides, satellite/shooting decay). `realtime` = `SystemTime::now()`, frame `dt` from actual frame pacing (clamped to `MAX_DT_SECONDS = 0.25` to absorb pacing hitches); `deterministic` = `wall_now = anchor + frame_count × fixed_dt`, frame `dt = fixed_dt` (clamp skipped — caller is trusted); `frozen` = `wall_now = anchor`, frame `dt = 0` (decay layers neither accumulate nor decay; great for cinematic stills). Headless `--dump-png` ignores this flag entirely — it has its own fixed dt + anchor schedule. |
| `--fixed-dt <f64>` | 0.016_666_666 | Simulated seconds per frame in `deterministic` mode (default = 1/60s, matching 60 Hz). Ignored in `realtime` and `frozen`. Negative values defensively clamped to 0 to avoid panicking `Duration::from_secs_f64`. |
| `--time-anchor <u64>` | 1_704_067_200 | Unix epoch seconds anchoring `wall_now` in `deterministic` and `frozen` modes (default = 2024-01-01 UTC, byte-identical to headless `HEADLESS_NOW_UNIX_SECS`). Promoted from `headless.rs` to a `pub const` in `config.rs` so both windowed and headless paths share the literal. Ignored in `realtime`. |

**Phase 6b (debug overlay):**

| Flag | Default | What |
|---|---:|---|
| `--debug-overlay-enabled <bool>` | false | Master enable for the debug HUD. When `true`: draws a stats overlay (fuchsia text on dark-purple α=0.55 BG, top-left, 8px margin) showing `FPS: %.1f  CPU: %.1f%%` re-rasterized every 250ms, plus a build-info overlay (green text on dark-green α=0.55 BG, bottom-right, 8px margin) showing the short git commit hash captured at compile time via the `git_version` crate (falls back to `"unknown"` for non-git checkouts). FPS smoother uses a 500ms accumulation window + EMA `0.6*prev + 0.4*new`; CPU smoother uses per-frame `(deltaCPU / dt) * 100` + EMA `0.8*prev + 0.2*new`. Procedural 5×7 bitmap glyph font (no font dep, retro pixel-art aesthetic matching the moon + planets + skyline); 2× glyph scale; single GPU pipeline + single R8 atlas + single instance buffer shared between text glyphs and BG rects (DEL=127 sentinel = solid block). Per-OS CPU sampling: Mach `task_info` on macOS, `/proc/self/stat` fields 14+15 on Linux, `GetProcessTimes` FILETIME on Windows. Disabled by default so the headless `--dump-png` SHA stays byte-identical to Phase 6c baseline. Collapses Swift's 2-flag `debugOverlayEnabled` + `showBuildInfo` into one. |

**Phase 6d (bench harness):**

| Flag | Default | What |
|---|---:|---|
| `--bench-frames <N>` | — | When set (and `--dump-png` is absent), runs `N` timed frames against a surfaceless `GpuPipelines::render_to_view` loop and exits. 1 warmup frame is discarded (absorbs lazy GPU init / shader compile / page-in skew). Per-frame timing waits on `device.poll(wgpu::PollType::wait_indefinitely())?` so deltas reflect GPU completion, not just submission. Stats (nearest-rank mean / p50 / p95 / p99 / max + cpu/frame from `CpuSampler::sample_process_cpu_seconds()` pre+post loop) are printed to stdout AND appended as one row to [`bench-results.md`](./bench-results.md). Surfaceless caveat: winit `Poll`→`Wait` and explicit `Fifo` gains can't be measured here — those need the windowed Phase 6b debug overlay. |
| `--bench-tag <label>` | (git short hash + `+dirty` from `git status --porcelain`; `"unknown"` if git isn't around) | Label written to the `bench-results.md` tag column. The default behavior auto-tags every row with the working-tree commit so result rows are self-describing across the per-fix commit cadence. Override for ad-hoc labels like `--bench-tag "baseline-release"` or `--bench-tag "fix-a-poll-wait"`. |

Defaults were carried over from the original Swift screensaver's `StarryDefaultsManager.swift` (removed; see git history), so the look didn't change with the port.

### Logging

The app uses `env_logger`. Crank verbosity via the `RUST_LOG` environment variable:

```bash
RUST_LOG=info cargo run    # default
RUST_LOG=debug cargo run   # see wgpu's chatter too
RUST_LOG=wgpu_core=warn,starry_rs=debug cargo run  # mix-and-match
```

## Layout

A Cargo workspace with two members:

```
starry-rs/
├── Cargo.toml                workspace root: members, default-members, [workspace.package], [workspace.dependencies]
├── README.md                 this file
├── PORT_PLAN.md              in-tree engineering scratchpad
│
├── starry-core/              library crate — window-agnostic; all simulation + GPU pipeline + WGSL + headless
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                pub mod declarations (no re-exports)
│       ├── config.rs             clap Config (65 flags incl. `--config <path>` + Phase 6c `--time-mode` / `--fixed-dt` / `--time-anchor` + Phase 6b `--debug-overlay-enabled` + Phase 6d `--bench-frames` / `--bench-tag`) + CLEAR_COLOR, LAYER_WIPE_COLOR + `HEADLESS_NOW_UNIX_SECS` pub const (shared by windowed Phase 6c det-mode default + headless) + BUILD_COMMIT pub const (Phase 6b, from `git_version!()` macro w/ fallback `"unknown"`) + RingStyle enum + Phase 6c TimeMode enum (`Realtime` / `Deterministic` / `Frozen`, serde-derived for TOML)
│       ├── toml_config.rs        Config files: TOML `key = value` → `--key=value` flags, parsed by clap (args_override_self) so CLI > file > defaults; path discovery + `user_config_path()`
│       ├── types.rs              Color + Point value types + random_star_color + debug_moon_color_premul (per-Galilean/Titan hue for --debug-moon-colors mode)
│       ├── buildings.rs          6 BuildingStyles + Building + tile-pattern lookup
│       ├── skyline.rs            Static world: building generation, sky-floor, flasher, periodic-clear timer
│       ├── skyline_renderer.rs   Per-frame sprite emitter (rate-clocked stars/lights/flasher)
│       ├── shooting_stars.rs     Shooting-stars layer: Poisson spawn, 18-segment trail, 15% fade-in
│       ├── satellites.rs         Satellites layer: exponential next-spawn, flasher-constrained band
│       ├── moon.rs               Phase math (Julian day, synodic month age) + traversal arc + MoonParams GPU-shared struct
│       ├── moon_texture.rs       Procedural 64×64 albedo (7 maria + hash noise) + CPU nearest upsample
│       ├── moon_renderer.rs      Moon GPU pipeline: BGL + 64B UBO + linear sampler + R8Unorm texture + resize-on-demand
│       ├── planet.rs             Keplerian J2000 ephemeris (8 planets), Austin TX observer, alt/az → screen mapping, nonce-driven random fallback, Saturn ring-tilt (Schlyter B) + ring-position-angle math, PlanetParams GPU-shared struct + MoonSpriteState struct + moon_sprite_states() (per-moon Keplerian orbital ephemeris for Galilean moons + Titan)
│       ├── planet_texture.rs     8 procedural albedo generators (Mercury/Venus/Mars/Jupiter/Saturn/Uranus/Neptune/Pluto) → 64×64 base → CPU nearest upsample to per-planet diameter; Saturn = pale-gold banded body-only (rings drawn geometrically in shader)
│       ├── planet_renderer.rs    Planet GPU pipeline: single shader for all 8 planets, per-frame per-planet UBO write, texture cache (HashMap<PlanetIdentity, Texture>), mipmap chain on upload (Swift parity), Saturn-aware quad-aspect 2.0 stretch
│       ├── engine.rs             Simulation orchestrator: Skyline + 3 layer renderers + Option<Moon> + planets HashMap + RNG + dt clock (wall_now: SystemTime injected). Phase 6c: `frame_with_dt(dt, wall_now)` doc now lists 3 callers (headless, Phase 6c det+frozen modes, unit tests) — no API change. Phase 6b: optional `DebugSmoothers` struct (FPS 500ms accum + 0.6/0.4 EMA; CPU per-frame 0.8/0.2 EMA) + `FrameOutput::debug_overlay: Option<DebugOverlayFrame>` (owned strings, ~30 bytes/frame, populated when `--debug-overlay-enabled`).
│       ├── gpu.rs                GpuPipelines — window-agnostic wgpu pipelines: persistent skyline texture (sprites batched, flushed every 0.1 s) + 3 TrailLayers (flasher/satellites/shooting drawn from CPU-side histories, no textures) + Option<MoonRenderer> + Option<PlanetRenderer> + planet-moons SpriteRenderer + Option<DebugOverlayRenderer>; at most 2 passes per frame (skyline flush, final). Also `request_adapter` / `request_device[_with_features]` — the one place every binary creates its wgpu device.
│       ├── surface.rs            SurfaceRenderer — surface config (sRGB, Fifo, Opaque) + resize + acquire/present around GpuPipelines; shared by starry-app and the macOS saver
│       ├── sprite.rs             Instanced-quad sprite pipeline w/ BlendMode::{Over, Additive} + grow-on-demand VBO
│       ├── trail.rs              CPU-side fading sprite history for flasher/satellites/shooting: each sprite drawn at color × f, f = max(f·keep − 1/2048, 0) (the old decay shader's curve for a full-brightness pixel)
│       ├── gpu_timing.rs         Per-render-pass GPU timestamps for the bench (TIMESTAMP_QUERY)
│       ├── composite.rs          Stateless N-layer compositor: draw_all(device, pass, &[&TextureView])
│       ├── cpu_sample.rs         Phase 6b: per-OS process-CPU sampler. macOS = Mach `task_info(MACH_TASK_BASIC_INFO + TASK_THREAD_TIMES_INFO)`; Linux = `/proc/self/stat` fields 14+15; Windows = `GetProcessTimes` FILETIME. Single `sample_cpu_seconds() -> f64` accessor; engine takes delta against last sample, divides by dt, multiplies by 100% for CPU%.
│       ├── font.rs               Phase 6b: procedural 5×7 bitmap font (no font dep, retro pixel-art aesthetic). 128-entry glyph table (printable ASCII); `t[127]` = DEL sentinel = solid 5×7 block, used by debug_overlay for BG rects (single pipeline + atlas serves text glyphs AND backgrounds).
│       ├── debug_overlay.rs      Phase 6b: DebugOverlayRenderer — single GPU pipeline + single R8 glyph atlas + single grow-on-demand instance buffer + 48-byte instance schema (position[f32;2] / size[f32;2] / uv_min[f32;2] / _pad[f32;2] / tint[f32;4]). Renders BOTH overlays: stats (top-left, fuchsia text on dark-purple α=0.55 BG, 8px margin, "FPS: %.1f  CPU: %.1f%%" re-rasterized every 250ms) + build-info (bottom-right, green text on dark-green α=0.55 BG, 8px margin, BUILD_COMMIT short hash). 2× glyph scale, GLYPH_ADVANCE_PX=10, LINE_HEIGHT_PX=16, TriangleStrip 4-vertex, top-down screen-px Y in CPU layout / shader flips to NDC. Initial instance capacity 128, grow `n.next_power_of_two().max(cap*2)`.
│       ├── bench.rs              Phase 6d: surfaceless GPU bench harness. `pub fn run_bench(cfg: &Config) -> Result<(), Box<dyn Error>>` (async via `pollster::block_on`). Boots the same `GpuPipelines` the windowed shell uses, renders into a single offscreen `Rgba8UnormSrgb` texture, runs 1 warmup frame (discarded — absorbs lazy GPU init / shader compile / page-in skew) then N timed frames each ending in `device.poll(wgpu::PollType::wait_indefinitely())?` so deltas reflect GPU completion not just submission. Wall-clock anchored at `UNIX_EPOCH + HEADLESS_NOW_UNIX_SECS + (i+1) * BENCH_DT_SECONDS` (warmup uses base_now). Stats via nearest-rank percentile (mean / p50 / p95 / p99 / max + cpu/frame from `CpuSampler::sample_process_cpu_seconds()` pre+post). Output: stdout summary + one appended row to `../bench-results.md` (auto-headered first write; in-tree path via `concat!(env!("CARGO_MANIFEST_DIR"), "/../bench-results.md")`). Default `--bench-tag` = `git rev-parse --short HEAD` + `+dirty` suffix from `git status --porcelain`. Surfaceless caveat documented in module docstring: winit `Poll`→`Wait` + explicit `Fifo` gains aren't observable here.
│       ├── headless.rs           Offscreen single-frame render to PNG (up to 8 passes direct-to-target, no ping-pong; imports `HEADLESS_NOW_UNIX_SECS` from `crate::config` for byte-stable moon phase + planet ephemerides — Phase 6c promoted the const out of headless.rs so windowed det-mode shares the literal; Phase 6b added Pass 8 debug-overlay render after Pass 7 moon, gated lazily on `frame_output.debug_overlay.is_some()`)
│       ├── shader.wgsl           Sprite vertex + fragment (pixel→NDC, round-disc, premultiplied output)
│       ├── moon.wgsl             Moon vertex + fragment (NDC quad, r²>1 discard, soft edge, terminator math, 3 modes, debug-colors override)
│       ├── planet.wgsl           Planet vertex + fragment (NDC quad sized from radiusPx + textureAspect stretch, cos_delta terminator math, 3 modes, soft-edge feather identical to moon shader, nearest-filter sampler for retro pixel-art look). Saturn fragment branch (`is_saturn = aspect > 1.0`) renders pale-gold banded body inside r ≤ 0.846 + geometric rings across r ∈ [0.93, 1.95] with 7-zone band selection (C / B-inner / B-outer / Cassini gap / A-inner / Encke gap / A-outer), edge-on guard `|sin_tilt| ≥ 0.01`, and 3 ring styles (smooth / flat-retro 4-color quant + 2×2 Bayer dither / chunky-pixel 16-step radial quant + checker dither)
│       ├── composite.wgsl        Composite vertex (3-vert fullscreen tri) + fragment (textureLoad passthrough)
│       └── debug.wgsl            Phase 6b: textured-quad shader with per-instance tint. TriangleStrip 4-vertex; corner derived from `vertex_index` via `(v & 1, (v >> 1) & 1)`. Vertex flips top-down screen-px Y to NDC via `1.0 - (y/H)*2`. Fragment samples R8 atlas, multiplies by tint RGBA. Single pipeline drives BOTH text glyphs (atlas alpha + colored tint) AND BG rects (DEL=127 sentinel = solid block + low-α tint).
│
├── starry-app/               lib + 3 binaries (see Packaging)
│   ├── build.rs              Windows only: embeds icon + VERSIONINFO + saver name (windows/starry.rc template)
│   └── src/
│       ├── main.rs               `starry-app`: Windows saver verbs, else CLI dispatch (window / --dump-png / --bench-frames)
│       ├── app.rs                winit ApplicationHandler: one View (window + WindowedGpu + Engine) per window; Windowed / Fullscreen-per-monitor / Preview(hwnd) modes
│       ├── gpu.rs                GpuPipelines — window-agnostic wgpu pipelines: persistent skyline texture (sprites batched, flushed every 0.1 s) + 3 TrailLayers (flasher/satellites/shooting drawn from CPU-side histories, no textures) + Option<MoonRenderer> + Option<PlanetRenderer> + planet-moons SpriteRenderer + Option<DebugOverlayRenderer>; at most 2 passes per frame (skyline flush, final). Also `request_adapter` / `request_device[_with_features]` — the one place every binary creates its wgpu device.
│       ├── saver.rs              Windows saver verb parsing, saver config (random seed unless pinned), `/c` config template
│       └── bin/                  starry-scr.rs (Windows .scr), starry-lock-feed.rs (GNOME lock-screen frame source)
├── starry-saver/             macOS cdylib: C FFI (create/frame/resize/destroy) used by the Swift .saver; never unwinds into the host
├── starry-saver-osx/         Swift ScreenSaverView + options panel + build-saver.sh (universal bundle)
├── wgpu-hal-patch/           vendored wgpu-hal 29.0.3 minus the macOS occlusion check (breaks legacyScreenSaver; still present in 31.0.1)
└── packaging/                build-windows.ps1, set_version.py, windows/ (installers + Inno + MSIX), gnome-extension/, branding/ (icon + make_icon.py)
```

The split keeps `starry-core` free of any winit/Surface entanglement so it can be embedded headlessly (CI tests, future tooling, alternate UI shells). `starry-app` is the thin windowed shell — instance creation, adapter pick, surface format selection, event loop, and CLI dispatch.

Phase 4 added the procedural moon: `moon.rs` (phase + traversal), `moon_texture.rs` (procedural albedo + upsample), `moon_renderer.rs` (wgpu pipeline + R8Unorm texture), and `moon.wgsl` (vertex + terminator fragment). Wall-clock time is now an injected parameter (`Engine::frame(wall_now: SystemTime)`) — windowed passes `SystemTime::now()`, headless anchors at `2024-01-01 UTC` for byte-stable determinism.

Phase 5a added 7 of the 8 planets (Mercury, Venus, Mars, Jupiter, Uranus, Neptune, Pluto — Saturn lands in 5b along with the rings): `planet.rs` (Keplerian J2000 ephemeris + alt/az → screen mapping with a hardcoded Austin TX observer, plus a per-engine `nonce: u64` rooted in `Config::seed` for deterministic random fallback positions), `planet_texture.rs` (7 procedural generators ported from `PlanetTexture.swift`), `planet_renderer.rs` (single shader handles all 7 planets via per-frame per-planet UBO writes, mipmap chain on upload for Swift parity, nearest-filter sampler for the intentional retro pixel-art look), and `planet.wgsl` (vertex + non-Saturn fragment branch with the same 3-mode terminator math as the moon). A follow-up commit added a 1-line subtractive-eps fix in `decay.wgsl` to escape the sRGB-8 quantization fixed point that was leaving permanent shooting-star trail residue (`max(s * keep − 1/2048, 0)`; eps ≈ 0.000488 linear; imperceptible at brighter values).

Phase 5b filled in Saturn (now all 8 planets are alive): `planet.rs` gained `saturn_ring_state(now)` (Schlyter B-formula tilt + celestial-pole position-angle rotation), `planet_texture.rs` gained a pale-gold banded body-only generator (no rings baked into the albedo — they're geometric), `planet.wgsl` gained a Saturn fragment branch with a 7-zone radial ring band selector (C / B-inner / B-outer / Cassini gap / A-inner / Encke gap / A-outer), an edge-on guard, and 3 user-pickable ring styles (`smooth` / `flat-retro` / `chunky-pixel`). Three new CLI flags (`--saturn-ring-style`, `--saturn-ring-tilt-angle`, `--saturn-ring-rotation-angle`) — the two angle flags are `Option<f64>` so absent = automatic, present = manual override.

Phase 5c brought the Rust port to **feature parity with the shipping Swift macOS build** by adding automatic point-sprite emission for the four Galilean moons (Io, Europa, Ganymede, Callisto) and Saturn's Titan. `planet.rs` gained a `MoonSpriteState` struct + `moon_sprite_states(parent, wall_now, parent_radius_px, parent_center_px, ring_tilt_deg, ring_rotation_deg, scale)` standalone function: per-moon orbital constants (semi-major axis in parent-radii, sidereal period in days, initial phase) → 2π·days/period angle → ecliptic XY → foreshorten Y by `sin(ring_tilt_deg)` (3° hardcoded for Jupiter; Saturn uses live ring-tilt) → 2D rotate by ring-rotation → scale by parent radius → near/far-side z-cull. `types.rs` gained `debug_moon_color_premul(name)` returning premultiplied-alpha RGBA per moon for `--debug-moon-colors` mode (Io = red, Europa = green, Ganymede = blue, Callisto = cyan, Titan = yellow at α = 1.0). The `Engine::FrameOutput` grew an 8th field (`planet_moons: &[SpriteInstance]`) populated by an inline single-pass emission loop in `frame_impl`. The `gpu.rs::GpuPipelines` gained an `Option<SpriteRenderer>` field for planet-moons (capacity 5, `BlendMode::Over`) — gated on `--planet-moons-enabled` so disabling fully Option-skips pipeline + VBO + viewport-UBO allocation. The new draw call slots into the existing composite pass between `planets.draw_all()` and `moon.draw()` (3 sub-draws inside the same composite pass — encode-pass count stays at 8). The headless plan grew from 6 passes to 7 (planet-moons inserted between Pass 5 planets and the now-renamed Pass 7 moon, gated lazily on `!frame_output.planet_moons.is_empty()`). Three new CLI flags (`--planet-moons-enabled`, `--jupiter-moon-scale`, `--saturn-moon-scale`); the existing `--debug-moon-colors` flag does double duty toggling both lunar-moon raw-albedo and per-planet-moon hue-distinction modes.

## License

MIT — same as the parent project. See [`../LICENSE.md`](../LICENSE.md).

## Packaging

`starry-app` builds three binaries:

| Binary | Purpose |
|---|---|
| `starry-app` | CLI + window (`cargo run`). Also accepts the Windows saver verbs, so `starry-app /s` runs the fullscreen exit-on-input saver on any OS. |
| `starry-scr` | Windows screensaver, shipped as `StarryNight.scr`. GUI subsystem (no console flash). `/s` = one borderless fullscreen window per monitor, exits on key / click / wheel / >10 px mouse move; `/p <hwnd>` = child window in the Settings preview box; `/c` or no args = create + open `%APPDATA%\starry\config.toml` in Notepad. A random seed each run unless the TOML sets `seed`. |
| `starry-lock-feed` | Frame source for the GNOME lock-screen extension: `starry-lock-feed <w> <h> [fps]` renders offscreen and hands frames over a shared tmpfs file + stdin/stdout handshake (protocol in the source header). Prefers wgpu's GL backend on Linux — on Asahi (Apple M1) Vulkan readback was ~250 MB/s (uncached), GL a steady 30 fps at 2560×1600. `RUST_LOG=starry_lock_feed=debug` logs per-phase timings. |

Config discovery (all platforms): `--config <path>` › user file (`%APPDATA%\starry\config.toml` on Windows, `$XDG_CONFIG_HOME` or `~/.config/starry/config.toml` elsewhere) › `./starry.toml`. TOML keys are the clap field names in **snake_case** (`shooting_stars_enabled`).

**GNOME lock screen** (`packaging/gnome-extension/starry-lockscreen@2bitoperations/`): while locked, spawns one feed per monitor and shows its frames in an `St.ImageContent` inserted directly above the UnlockDialog's `_backgroundGroup` (private API, written against GNOME Shell 48.0). GNOME's own clock and password prompt stay on top and keep handling authentication; if a feed dies, the stock blurred wallpaper shows through. Feeds stop on unlock, while the lock screen is faded to black, and while monitors are in power-save. Measured on an M1 (Asahi, 2560×1600 @ 30 fps): +18% of a core in gnome-shell, 44% in the feed, zero once the screen blanks.

**Testing the extension without logging out**: run a throwaway `gnome-shell --headless --virtual-monitor WxH --wayland-display test-0` inside `dbus-run-session` with `XDG_DATA_HOME` / `XDG_CONFIG_HOME` / `XDG_CACHE_HOME` pointed at a temp dir (isolates extensions and dconf from your real session), plus a small helper extension that calls `Main.screenShield.lock()`, `_wakeUpScreen()`, and `Shell.Screenshot` — that's how it was validated.

**Release packages** (`.github/workflows/build.yml`): every PR/master/main build runs a `version` job and passes that version via `packaging/set_version.py` into `Cargo.toml`, `Cargo.lock`, and `Info.plist`. Artifacts uploaded: `StarryNight-macos-universal.saver.zip` (arm64 + x86_64, macOS 13+), three Windows x64 packages built via `packaging/build-windows.ps1` with static MSVC CRT (`+crt-static` in `.cargo/config.toml`) — `starry-night-<ver>-windows-x64-install.exe` (Inno Setup 6 wizard), `starry-night-<ver>-windows-x64.zip` (portable + `install.cmd` / `install.ps1` with Add/Remove Programs parity), and `starry-night-<ver>-windows-x64.msix` (Store-ready MSIX packaging `starry-app.exe`) — plus `starry-night_<ver>_{amd64,arm64}.deb` (`cargo deb -p starry-app`). Pushes to `master`/`main` automatically commit the bumped `Cargo.toml` / `Cargo.lock` / `Info.plist` (`[skip ci]`), tag `v<major>.<minor>.<patch>`, and publish a GitHub Release (manual `v*` tags publish as-is). Nothing is code-signed: that needs a paid Apple Developer ID (Gatekeeper / notarization) and a Windows code-signing certificate (SmartScreen), so first launch shows a warning on both.

**Icon**: `packaging/branding/make_icon.py` draws the 32×32 pixel-art icon (`uv run --with pillow python packaging/branding/make_icon.py`); `starry-app/build.rs` embeds `starry.ico` into the Windows executables.
