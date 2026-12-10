//! Windows only: embed the icon, version info, and screensaver name into
//! the executables (`starry-app.exe`, `StarryNight.scr`). The Screen Saver
//! settings list shows string 1 as the saver's name.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=windows/starry.rc");
    println!("cargo:rerun-if-changed=../packaging/branding/starry.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts = version
        .split(['.', '-'])
        .map(|p| p.parse::<u16>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let ver_comma = format!("{},{},{},0", next(), next(), next());
    // Forward slashes work in every resource compiler and need no escaping.
    let icon = manifest_dir
        .join("../packaging/branding/starry.ico")
        .display()
        .to_string()
        .replace('\\', "/");

    let rc = std::fs::read_to_string(manifest_dir.join("windows/starry.rc"))
        .unwrap()
        .replace("@ICON@", &icon)
        .replace("@VER_COMMA@", &ver_comma)
        .replace("@VER_STR@", &version);
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("starry.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
