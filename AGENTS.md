# AI Agents Instructions

I always, always, always want you to discuss any changes you want to make (and their tradeoffs, if any,) before actually making them.

This project is supposed to serve as a fun learning test bed for agentic programming, and as such, our tone should always be lighthearted and welcoming.

## What this is

A homage to the After Dark *Starry Night* screensaver. The whole engine is Rust + wgpu in
[`starry-rs/`](starry-rs/), shipped as:

- **macOS**: `StarryNight.saver` (Swift `ScreenSaverView` → Rust cdylib over a C FFI), universal arm64 + x86_64, macOS 13+.
- **Windows**: `StarryNight.scr` plus per-user install scripts.
- **Linux / GNOME 48**: a `.deb` with a lock-screen extension that draws the live sky behind GNOME's own clock and password prompt.

The original Swift/Metal screensaver was removed once the port reached parity. It's in git
history if you ever need the old ground truth.

[`starry-rs/README.md`](starry-rs/README.md) is the detailed reference: CLI flags, file
layout, packaging, phase history. [`starry-rs/PORT_PLAN.md`](starry-rs/PORT_PLAN.md) is the
historical engineering scratchpad from the port.

## Workspace map (`starry-rs/`)

| Crate / dir | Role |
|---|---|
| `starry-core` | Library, window-agnostic. Holds all simulation, GPU pipelines, WGSL, headless PNG, bench, and config. |
| `starry-app` | Lib + 3 bins: `starry-app` (window / CLI), `starry-scr` (Windows `.scr`), `starry-lock-feed` (GNOME frame source). |
| `starry-saver` | macOS cdylib: `starry_create_with_toml` / `starry_frame` / `starry_resize` / `starry_destroy`. |
| `starry-saver-osx` | Swift view, options panel (`RustDefaultsManager` writes TOML), `build-saver.sh`. |
| `wgpu-hal-patch` | Vendored wgpu-hal 29.0.3 without the macOS occlusion check, which stops rendering inside `legacyScreenSaver`. Still needed as of wgpu 31.0.1. |
| `packaging/` | `windows/` install scripts, `gnome-extension/`, `branding/` (icon + `make_icon.py`). |

### `starry-core/src` at a glance

- **Simulation**:
  - `engine.rs` orchestrates; `frame(wall_now)` / `frame_with_dt(dt, wall_now)` → `FrameOutput`.
  - `skyline.rs` + `buildings.rs` + `skyline_renderer.rs`: buildings, stars, window lights, beacon.
  - `shooting_stars.rs`, `satellites.rs`.
  - `moon.rs` + `moon_texture.rs` handle phase and traversal.
  - `planet.rs` + `planet_texture.rs`: Keplerian ephemeris for 8 planets, Saturn rings, Galilean moons + Titan.
  - `types.rs`.
- **GPU**:
  - `gpu.rs` holds `GpuPipelines`, which renders a `FrameOutput` into any `TextureView`. It also has `request_adapter` / `request_device`, the one place a device is created.
  - `surface.rs` holds `SurfaceRenderer`: surface config (sRGB, Fifo, Opaque) + resize + acquire/present. Used by the winit shell and the macOS saver.
  - Per-layer renderers: `sprite.rs`, `trail.rs`, `composite.rs`, `moon_renderer.rs`, `planet_renderer.rs`, `debug_overlay.rs` + `font.rs`. Each `.wgsl` sits next to its `.rs`.
- **Modes**: `headless.rs` (`--dump-png`), `bench.rs` (`--bench-frames`).
- **Config**: `config.rs` is the clap `Config`, the single schema. `toml_config.rs` reads config files.
- **Misc**: `cpu_sample.rs` provides per-OS process CPU for the debug overlay.

Render order per frame:
1. Skyline sprite pass into the persistent skyline texture. New sprites are batched and written every 0.1 s (or on a wipe), not every frame.
2. One final pass: clear, composite the skyline texture, then draw the flasher, satellites and shooting stars straight from their CPU-side sprite histories (`trail.rs`), then planets, planet-moons, the moon, and the debug overlay.

**Fullscreen passes are the cost.** Apple GPUs are tile-based: any pass that loads a full-screen attachment reads and writes all of it (~80 MB at 6K), whatever it draws. The old design (decay ping-pong textures for the three trail layers) spent ~9 ms of GPU per frame at 6016x3384; the current one spends ~1 ms. Don't add fullscreen passes or layer textures for sparse content. `--bench-frames` prints per-pass GPU time (timestamp queries) to check.

## Conventions

- **Config files are just flags.** Each TOML `key = value` becomes `--key=value` (snake_case key → kebab-case flag) ahead of the real CLI args. `Config` is parsed once with `args_override_self`, so precedence is defaults < TOML < CLI.
  - **Adding a setting = adding a field to `Config`.** Nothing else.
  - The `every_flag_is_reachable_from_toml` test enforces that every flag is `--<field-name>` and takes a value. Bools use `ArgAction::Set` (`--moon-enabled false`).
  - If the macOS options panel should expose it, add it to `RustDefaultsManager.swift` / `StarryConfigPanel.swift`.
- **Wall-clock time is injected** (`wall_now: SystemTime`), never fetched inside the simulation. Headless uses `HEADLESS_NOW_UNIX_SECS` (2024-01-01 UTC) for byte-stable output.
- **Determinism.** All randomness seeds from `Config::seed`. Resizes rebuild the `Engine` with the same seed. The screensavers pick a random seed per run unless the user's TOML sets `seed`.
- **Headless SHA = refactor test.** From `starry-rs/`, with no user config in the way:
  ```bash
  XDG_CONFIG_HOME=$(mktemp -d) cargo run --release -- --dump-png /tmp/x.png && shasum -a 256 /tmp/x.png
  ```
  - Current baseline (seed 42, 1280×800): `fa18430a5c95b13a895d6eebdbf85e9e88fce9b8a8b82d480c3921f9ba5dfd2f`.
  - A refactor must keep it. A visual change updates this line.
- **Optional layers cost nothing when off.** Disabled layers are `Option::None` and allocate no GPU resources.
- **Never panic across FFI.** `starry-saver` returns null on setup failure and wraps every `extern "C"` fn in `catch_unwind`, because a panic would abort `legacyScreenSaver`.
- **Pinned versions.** The toolchain is pinned in `starry-rs/rust-toolchain.toml`. Dependency versions live in `[workspace.dependencies]`. wgpu stays on 29 until a deliberate upgrade (it reshapes its API every release, and the hal patch must be redone).
- **No re-exports** from `starry-core/lib.rs`; use explicit paths (`starry_core::config::Config`).
- **Lint bar**: `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings`. Also clippy `--target aarch64-unknown-linux-gnu` and `--target x86_64-pc-windows-msvc` for platform-gated code. The `wgpu-hal-patch` build.rs warning is upstream noise.

## Building, testing, running

```bash
cd starry-rs
cargo run                                  # window
cargo run -- --dump-png /tmp/starry.png    # headless single frame
cargo test --workspace
starry-saver-osx/build-saver.sh            # macOS .saver (STARRY_ARCHS=aarch64 for a quick arm-only build)
```

On Homebrew rustup, `cargo` may not be on `PATH`. Use
`export PATH="$(dirname $(rustup which cargo)):$PATH"`.

**macOS saver testing:** after installing a new `.saver`, run `killall legacyScreenSaver`
before testing. macOS does not reload a replaced bundle on its own, so you'd be testing
stale code.

**GNOME extension testing:** see the Packaging section of `starry-rs/README.md`. It runs
in a throwaway headless `gnome-shell` with isolated XDG dirs, so your real session is never
touched.

CI (`.github/workflows/build.yml`) builds and tests every platform, uploads the packages
(including Windows `-install.exe`, portable `.zip`, and Store-ready `.msix` built with
`+crt-static` in `starry-rs/.cargo/config.toml`), and on pushes to `master`/`main`
automatically commits the next `v<major>.<minor>.<patch>` version bump to
`starry-rs/Cargo.toml`, `starry-rs/Cargo.lock`, and `starry-rs/starry-saver-osx/Info.plist`
(`[skip ci]`), tags it, and publishes a GitHub Release (manual `v*` tags also publish).

## Known quirks

- **macOS saver preferences** live in the `legacyScreenSaver` sandbox container
  (`~/Library/Containers/com.apple.ScreenSaver.Engine.legacyScreenSaver/Data/Library/Preferences/ByHost/`),
  via `ScreenSaverDefaults`. Outside the saver host, the same API reads a different,
  empty domain.
- **Nothing is code-signed.** That needs a paid Apple Developer ID and a Windows signing
  certificate, so expect Gatekeeper / SmartScreen prompts on first install.
- **Asahi Linux**: the lock feed prefers wgpu's GL backend. Vulkan buffer readback is
  uncached there (~250 MB/s). `WGPU_BACKEND` overrides it.

## Documentation guidelines

Changes that alter behavior, file roles, or architecture also update the docs:
- this file, when conventions or the workspace map change;
- [`starry-rs/README.md`](starry-rs/README.md) for flags, layout, packaging, and status;
- the top-level [`README.md`](README.md) for user-facing install steps and the feature list.

## Coding guidelines

Simplicity and understandability are highly valued. Use fancy performance
optimizations only when they significantly improve rendering speed or efficiency.
Follow standard Rust idioms, and Swift best practices in `starry-saver-osx/`.
