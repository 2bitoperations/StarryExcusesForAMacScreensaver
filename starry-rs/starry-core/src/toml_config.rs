//! TOML configuration files.
//!
//! Precedence: explicit CLI flag > TOML file > clap defaults.
//!
//! A config file is treated as *more command-line flags*: every top-level
//! `key = value` becomes `--key=value` (snake_case keys map to the
//! kebab-case flags, so `stars_fraction = 0.7` is `--stars-fraction=0.7`).
//! Those go in front of the real CLI arguments and `Config` is parsed once
//! with clap's `args_override_self`, so a flag given on the command line
//! simply overrides the same flag from the file.
//!
//! That makes clap the only schema. Unknown keys and bad values are
//! rejected with clap's own messages, enums accept exactly the CLI value
//! names (`"random-when-below"`), and adding a flag to `Config` needs no
//! edits here. (An earlier version mirrored every field by hand in a
//! `PartialConfig` struct — four edits per new flag.)

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::Parser;

use crate::config::Config;

/// Keys a config file may not set: `config` would let a file name itself.
const FORBIDDEN_KEYS: &[&str] = &["config"];

/// The per-user config file location (whether or not it exists yet).
///
/// - Windows: `%APPDATA%\starry\config.toml`
/// - elsewhere: `$XDG_CONFIG_HOME/starry/config.toml`, falling back to
///   `$HOME/.config/starry/config.toml`
///
/// Public so the screensaver's configure mode can create and open the
/// same file the loader reads.
pub fn user_config_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("starry").join("config.toml"))
}

/// Convert TOML text into `--flag=value` arguments for `Config`.
///
/// Only flat scalar values are accepted; anything else (arrays, tables,
/// dates) is an error naming the key.
pub fn toml_to_args(toml_str: &str) -> Result<Vec<String>, String> {
    let table: toml::Table = toml_str.parse().map_err(|e| format!("{e}"))?;
    let mut args = Vec::with_capacity(table.len());
    for (key, value) in table {
        if FORBIDDEN_KEYS.contains(&key.as_str()) {
            return Err(format!("`{key}` can't be set from a config file"));
        }
        let value = match value {
            toml::Value::String(s) => s,
            toml::Value::Integer(i) => i.to_string(),
            toml::Value::Float(f) => f.to_string(),
            toml::Value::Boolean(b) => b.to_string(),
            other => {
                return Err(format!(
                    "`{key}`: expected a single value, got {}",
                    other.type_str()
                ));
            }
        };
        // `--flag=value` (not two args) so negative numbers aren't
        // mistaken for flags.
        args.push(format!("--{}={value}", key.replace('_', "-")));
    }
    Ok(args)
}

/// Discover which TOML config file to load.
///
/// Priority (first hit wins): explicit `--config <path>` (an error if it
/// doesn't exist — the user asked for it by name), then
/// [`user_config_path`], then `./starry.toml`. Auto-discovered paths
/// silently fall through if they don't exist.
fn discover_config_path(cli_config: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(path) = cli_config {
        if path.exists() {
            return Ok(Some(path.to_path_buf()));
        }
        return Err(format!(
            "--config {} not found (explicit path must exist)",
            path.display()
        ));
    }
    if let Some(p) = user_config_path()
        && p.exists()
    {
        return Ok(Some(p));
    }
    let cwd_path = PathBuf::from("./starry.toml");
    if cwd_path.exists() {
        return Ok(Some(cwd_path));
    }
    Ok(None)
}

/// Parse a TOML string into a `Config` (defaults < TOML), then stamp in
/// `width`/`height` — the real surface size always wins. Errors are logged
/// and the defaults are used, because the caller (the macOS screensaver)
/// has nowhere to show them.
pub fn load_config_from_toml_str(toml_str: &str, width: u32, height: u32) -> Config {
    let mut cfg = match toml_to_args(toml_str).and_then(|args| {
        Config::try_parse_from(std::iter::once("starry-rs".to_string()).chain(args))
            .map_err(|e| e.to_string())
    }) {
        Ok(cfg) => cfg,
        Err(e) => {
            log::warn!("starry: invalid TOML config, using defaults: {e}");
            Config::default()
        }
    };
    cfg.width = width.max(1);
    cfg.height = height.max(1);
    cfg
}

/// Full CLI + TOML + defaults parse from the process arguments — the
/// entry point binaries should use instead of `Config::parse()`. Exits
/// with clap's usual output for `--help`, `--version`, and bad flags.
pub fn load_config_from_env() -> Result<Config, String> {
    let argv: Vec<OsString> = std::env::args_os().collect();
    if let Err(e) = Config::try_parse_from(&argv) {
        e.exit();
    }
    load_config_from_args(argv)
}

/// Layered parse of an explicit argv (`argv[0]` is the program name).
pub fn load_config_from_args<I, T>(argv: I) -> Result<Config, String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let argv: Vec<OsString> = argv.into_iter().map(Into::into).collect();
    let cli = Config::try_parse_from(&argv).map_err(|e| e.to_string())?;

    let Some(path) = discover_config_path(cli.config.as_deref())? else {
        return Ok(cli);
    };
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let file_args = toml_to_args(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    log::debug!("loaded TOML config from {}", path.display());

    // The CLI alone parsed fine above, so any error now comes from the file.
    let merged = argv
        .iter()
        .take(1)
        .cloned()
        .chain(file_args.into_iter().map(OsString::from))
        .chain(argv.iter().skip(1).cloned());
    Config::try_parse_from(merged).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn tempdir() -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("starry-rs-toml-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn with_config(contents: &str, cli: &[&str]) -> Result<Config, String> {
        let dir = tempdir();
        let path = dir.join("config.toml");
        std::fs::write(&path, contents).unwrap();
        let mut argv = vec!["starry-rs", "--config", path.to_str().unwrap()];
        argv.extend_from_slice(cli);
        let result = load_config_from_args(argv);
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    #[test]
    fn toml_becomes_flags() {
        let args = toml_to_args("seed = 7\nmoon_enabled = false\nstars_fraction = 0.25\n").unwrap();
        assert_eq!(
            args,
            ["--moon-enabled=false", "--seed=7", "--stars-fraction=0.25"]
        );
    }

    #[test]
    fn cli_overrides_toml_overrides_defaults() {
        let cfg = with_config(
            "seed = 100\nwidth = 1920\nstars_fraction = 0.9\n",
            &["--seed", "555"],
        )
        .unwrap();
        assert_eq!(cfg.seed, 555, "CLI must win over TOML");
        assert_eq!(cfg.width, 1920, "TOML must win over default");
        assert!((cfg.stars_fraction - 0.9).abs() < 1e-12);
        assert_eq!(cfg.height, 800, "untouched field stays default");
    }

    #[test]
    fn enums_negatives_and_options_round_trip() {
        let cfg = with_config(
            "planet_below_horizon_behavior = \"random-when-below\"\n\
             saturn_ring_tilt_angle = -12.5\n\
             saturn_ring_style = \"chunky-pixel\"\n",
            &[],
        )
        .unwrap();
        assert_eq!(
            cfg.planet_below_horizon_behavior,
            crate::planet::BelowHorizonBehavior::RandomWhenBelow
        );
        assert_eq!(cfg.saturn_ring_tilt_angle, Some(-12.5));
        assert_eq!(cfg.saturn_ring_style, crate::config::RingStyle::ChunkyPixel);
    }

    #[test]
    fn unknown_key_rejected() {
        let err = with_config("stars_fractoin = 0.7\n", &[]).unwrap_err();
        assert!(err.contains("stars-fractoin"), "got: {err}");
    }

    #[test]
    fn bad_value_and_nested_values_rejected() {
        assert!(with_config("seed = \"lots\"\n", &[]).is_err());
        assert!(with_config("seed = [1, 2]\n", &[]).is_err());
        assert!(with_config("config = \"other.toml\"\n", &[]).is_err());
    }

    #[test]
    fn explicit_config_missing_is_hard_error() {
        let err = load_config_from_args([
            "starry-rs",
            "--config",
            "/tmp/starry-rs-test-no-such-file-asdfqwer.toml",
        ])
        .unwrap_err();
        assert!(err.contains("not found"), "got: {err}");
    }

    #[test]
    fn toml_str_loader_keeps_surface_size_and_survives_garbage() {
        let cfg = load_config_from_toml_str("seed = 9\nwidth = 5\n", 640, 480);
        assert_eq!((cfg.seed, cfg.width, cfg.height), (9, 640, 480));
        let cfg = load_config_from_toml_str("not toml at all", 10, 20);
        assert_eq!((cfg.seed, cfg.width), (Config::default().seed, 10));
    }

    /// TOML keys are field names; that only works if every flag is the
    /// field name in kebab-case and takes a value.
    #[test]
    fn every_flag_is_reachable_from_toml() {
        for arg in Config::command().get_arguments() {
            let id = arg.get_id().as_str();
            if matches!(id, "help" | "version") {
                continue;
            }
            assert_eq!(
                arg.get_long(),
                Some(id.replace('_', "-").as_str()),
                "flag for `{id}` must be --{}",
                id.replace('_', "-")
            );
            assert!(arg.get_action().takes_values(), "`{id}` must take a value");
        }
    }
}
