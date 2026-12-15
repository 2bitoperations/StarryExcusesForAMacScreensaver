//! Windows-screensaver-style command-line handling, shared by the
//! `starry-scr` binary (shipped as `StarryNight.scr`) and `starry-app`.
//!
//! Windows launches a `.scr` with one of these argument forms
//! (case-insensitive, `/` or `-` prefix, value after `:` or as the next
//! argument):
//!
//! | args            | meaning                                         |
//! |-----------------|-------------------------------------------------|
//! | `/s`            | run fullscreen, exit on user input              |
//! | `/p <hwnd>`     | draw inside the Settings dialog's preview box  |
//! | `/c[:<hwnd>]`   | show configuration                              |
//! | *(none)*        | same as `/c` (double-clicking the `.scr`)       |
//!
//! `/a` (legacy Win9x password change) is not supported and exits quietly.
//! The fullscreen mode also works on macOS and Linux (`starry-app /s`),
//! which is handy for testing the exit-on-input behaviour.

use std::path::Path;

use starry_core::config::Config;
use starry_core::toml_config::{load_config_from_args, user_config_path};
use winit::event_loop::{ControlFlow, EventLoop};

use crate::app::{App, Mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaverMode {
    Fullscreen,
    /// Parent window handle (`HWND`) of the Settings preview box.
    Preview(isize),
    Configure,
    /// Recognised but unsupported (`/a`); caller should just exit.
    Unsupported,
}

/// Parse Windows screensaver args (excluding argv[0]). Returns `None` when
/// the args don't look like screensaver args at all, so `starry-app` can
/// fall through to its normal clap CLI. `no_args_means_configure` is true
/// for the `.scr` binary, where an empty command line means "configure".
pub fn parse_saver_args(args: &[String], no_args_means_configure: bool) -> Option<SaverMode> {
    let Some(first) = args.first() else {
        return no_args_means_configure.then_some(SaverMode::Configure);
    };
    let flag = first
        .strip_prefix('/')
        .or_else(|| first.strip_prefix('-'))?;
    // Long flags like `--seed` must not be mistaken for `/s`.
    if flag.starts_with('-') {
        return None;
    }
    let (key, inline_val) = match flag.split_once(':') {
        Some((k, v)) => (k, Some(v)),
        None => (flag, None),
    };
    let value = inline_val.or(args.get(1).map(String::as_str));
    match key.to_ascii_lowercase().as_str() {
        "s" => Some(SaverMode::Fullscreen),
        "p" | "l" => value
            .and_then(|v| v.trim().parse::<isize>().ok())
            .filter(|&h| h != 0)
            .map(SaverMode::Preview),
        "c" => Some(SaverMode::Configure),
        "a" => Some(SaverMode::Unsupported),
        _ => None,
    }
}

/// Config for screensaver runs: defaults < user TOML file. Command-line
/// flags are not consulted (the args are Windows screensaver verbs).
pub fn saver_config() -> Result<Config, String> {
    let mut cfg = load_config_from_args(["starry-app"])?;
    // A screensaver should look different each time it starts. A seed set
    // explicitly in the TOML file still wins.
    if !toml_sets_seed() {
        cfg.seed = rand::random();
    }
    Ok(cfg)
}

fn toml_sets_seed() -> bool {
    user_config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.parse::<toml::Table>().ok())
        .is_some_and(|t| t.contains_key("seed"))
}

/// Run a parsed screensaver mode to completion.
pub fn run(mode: SaverMode) -> Result<(), Box<dyn std::error::Error>> {
    let app_mode = match mode {
        SaverMode::Unsupported => return Ok(()),
        SaverMode::Configure => return open_config_file(),
        SaverMode::Fullscreen => Mode::Fullscreen,
        SaverMode::Preview(hwnd) => Mode::Preview(hwnd),
    };
    let config = saver_config()?;
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(config, app_mode);
    event_loop.run_app(&mut app)?;
    Ok(())
}

const CONFIG_TEMPLATE: &str = r#"# Starry Night screensaver settings.
# Uncomment a line and change its value; it takes effect the next time the
# screensaver starts. Every option matches a `starry-app --<name>` flag,
# spelled with underscores instead of dashes (run `starry-app --help` for
# the full list and defaults).

# seed = 42                      # fixed skyline; omit for a new one each run
# stars_fraction = 0.45
# lights_fraction = 0.53
# shooting_stars_enabled = true
# satellites_enabled = true
# moon_enabled = true
# moon_diameter_percent = 0.073   # fraction of screen width
# planets_enabled = true
# planet_moons_enabled = true
# max_fps = 60                   # lower (e.g. 30) to cut GPU load
# debug_overlay_enabled = false
"#;

/// `/c`: create the user config file from a template if needed, then open
/// it in the platform's text editor. A native settings dialog may replace
/// this later; a commented TOML file is the honest MVP.
fn open_config_file() -> Result<(), Box<dyn std::error::Error>> {
    let path = user_config_path().ok_or("cannot determine user config directory")?;
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, CONFIG_TEMPLATE)?;
    }
    open_in_editor(&path)?;
    Ok(())
}

fn open_in_editor(path: &Path) -> std::io::Result<()> {
    let mut cmd = if cfg!(windows) {
        std::process::Command::new("notepad.exe")
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-t");
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(path).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str], cfg: bool) -> Option<SaverMode> {
        let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse_saver_args(&v, cfg)
    }

    #[test]
    fn windows_verbs() {
        assert_eq!(p(&["/s"], true), Some(SaverMode::Fullscreen));
        assert_eq!(p(&["/S"], true), Some(SaverMode::Fullscreen));
        assert_eq!(p(&["-s"], true), Some(SaverMode::Fullscreen));
        assert_eq!(p(&["/p", "1234"], true), Some(SaverMode::Preview(1234)));
        assert_eq!(p(&["/P:5678"], true), Some(SaverMode::Preview(5678)));
        assert_eq!(p(&["/c:99"], true), Some(SaverMode::Configure));
        assert_eq!(p(&["/c"], true), Some(SaverMode::Configure));
        assert_eq!(p(&["/a", "1"], true), Some(SaverMode::Unsupported));
    }

    #[test]
    fn empty_args() {
        assert_eq!(p(&[], true), Some(SaverMode::Configure));
        assert_eq!(p(&[], false), None);
    }

    #[test]
    fn normal_cli_falls_through() {
        assert_eq!(p(&["--seed", "4"], false), None);
        assert_eq!(p(&["--dump-png", "x.png"], false), None);
        assert_eq!(p(&["/p"], true), None); // missing hwnd
        assert_eq!(p(&["/p", "0"], true), None);
    }

    #[test]
    fn template_is_valid_toml_for_partial_config() {
        // Every commented key must be a real option once uncommented.
        let uncommented: String = CONFIG_TEMPLATE
            .lines()
            .filter_map(|l| l.strip_prefix("# "))
            .filter(|l| l.contains(" = "))
            .map(|l| l.split('#').next().unwrap().trim().to_string() + "\n")
            .collect();
        let parsed = starry_core::toml_config::toml_to_args(&uncommented).and_then(|args| {
            <starry_core::config::Config as clap::Parser>::try_parse_from(
                std::iter::once("starry".to_string()).chain(args),
            )
            .map_err(|e| e.to_string())
        });
        assert!(parsed.is_ok(), "{parsed:?}\n{uncommented}");
    }
}
