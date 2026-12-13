# StarryExcusesForAMacScreensaver

[![License](https://img.shields.io/badge/license-MIT-green.svg?style=flat)](LICENSE.md)
[![Build & Test](https://github.com/2bitoperations/StarryExcusesForAMacScreensaver/actions/workflows/build.yml/badge.svg)](https://github.com/2bitoperations/StarryExcusesForAMacScreensaver/actions)

A screensaver inspired by the AfterDark *Starry Night* screensaver from the late 90s —
for macOS, Windows, and the GNOME lock screen on Linux.

## What's here

The entire simulation and rendering engine is written in **Rust + wgpu** (`starry-rs/`).
Each platform gets a thin native wrapper:

| Platform | What you install | Wrapper |
|---|---|---|
| macOS 13+ (Apple Silicon + Intel) | `StarryNight.saver` | Swift `ScreenSaverView` (`starry-rs/starry-saver-osx/`) loads the Rust dylib and hands it a `CAMetalLayer` |
| Windows (x64) | `StarryNight.scr` | `starry-scr` binary: handles the `/s`, `/p <hwnd>`, `/c` screensaver verbs (`starry-rs/starry-app/`) |
| Linux / GNOME 48 | `starry-night_*.deb` | GNOME Shell extension draws the live sky behind the stock lock screen (clock + password prompt stay GNOME's own) via the `starry-lock-feed` helper |

The original Swift/Metal implementation that predates the Rust port has been removed.
It served as the visual ground-truth during the port; with the Rust side at full feature
parity there was no reason to keep two codebases.

## Features

- Procedural city skyline with randomised buildings and window lights
- Stars, shooting stars, satellites, a flashing rooftop beacon
- Moon with real-world phase (Julian-day math), traversal arc, three terminator modes
- All 8 planets with Keplerian J2000 ephemeris, procedural textures, phase shading,
  and Saturn's rings (three ring styles)
- Galilean moons (Io, Europa, Ganymede, Callisto) and Titan as orbital dot sprites
- Live options panel with editable value fields, per-tab restore-defaults, and a
  "locked to Jupiter scale" planet-sizing mode
- FPS / CPU debug overlay
- Windows screensaver (`.scr`, multi-monitor, Settings-dialog preview) and GNOME lock-screen sky
- Headless `--dump-png` mode; deterministic seed mode for regression testing

## Installing

Grab the packages from the [latest release](https://github.com/2bitoperations/StarryExcusesForAMacScreensaver/releases)
(or the artifacts of any CI run). None of them are code-signed yet, so expect a
Gatekeeper / SmartScreen warning the first time.

- **macOS** — unzip, double-click `StarryNight.saver`, then pick it in
  System Settings → Screen Saver.
- **Windows** — run `starry-night-<ver>-windows-x64-install.exe` for the graphical
  wizard, or unzip `starry-night-<ver>-windows-x64.zip` and double-click `install.cmd`
  (`powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1`). Installs per
  user (no admin), registers in Add/Remove Programs, and opens Screen Saver Settings.
  *Settings…* opens `%APPDATA%\starry\config.toml`. Uninstall via Add/Remove Programs or
  `uninstall.cmd`. (A Store-ready `.msix` artifact is also produced by CI.)
- **Linux (GNOME 48)** — `sudo apt install ./starry-night_*_$(dpkg --print-architecture).deb`,
  then `gnome-extensions enable starry-lockscreen@2bitoperations` and log out and back in
  (GNOME on Wayland only discovers new extensions at login). Lock the screen and wake it:
  the sky replaces the blurred wallpaper. Settings live in `~/.config/starry/config.toml`.
  `starry-app` (a plain window) and `starry-app /s` (fullscreen, exits on input) are
  included too.

Every platform reads the same TOML options (keys are the `starry-app --help` flag names
with underscores, e.g. `shooting_stars_enabled = false`); the macOS options panel writes
them for you.

## Building (macOS)

```bash
cd starry-rs/starry-saver-osx
bash build-saver.sh        # universal Rust + Swift bundle in starry-rs/target/release/
open ../target/release/StarryNight.saver   # installs it (System Settings asks to confirm)
killall legacyScreenSaver  # force-reload the screensaver host before testing (macOS caches the old bundle)
```

See [`starry-rs/README.md`](starry-rs/README.md) for the full build guide, CLI flags,
and cross-platform (Linux / Windows) instructions.

## Provenance

Originally forked from https://github.com/kimar/DeveloperExcuses and
https://github.com/evangreen/starryn.

## License

See [LICENSE.md](LICENSE.md)
