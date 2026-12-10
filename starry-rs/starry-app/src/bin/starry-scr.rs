//! `starry-scr` — the Windows screensaver binary. Release packaging copies
//! it to `StarryNight.scr`. Built with the GUI subsystem on Windows so
//! launching it never flashes a console window (which is why it is a
//! separate binary from the console-subsystem `starry-app` CLI).
//!
//! Understands the standard `/s`, `/p <hwnd>`, `/c` verbs; see
//! `starry_app::saver`. It builds on every platform so CI and local dev
//! can exercise it (`starry-scr /s` gives the fullscreen saver anywhere).

#![cfg_attr(windows, windows_subsystem = "windows")]

use starry_app::saver::{SaverMode, parse_saver_args, run};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Unknown verbs: do nothing rather than guess (Windows ignores us).
    let mode = parse_saver_args(&args, true).unwrap_or(SaverMode::Unsupported);
    run(mode)
}
