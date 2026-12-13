"""Update the workspace version across Cargo.toml, Cargo.lock, and macOS Info.plist.

Usage:
    python3 starry-rs/packaging/set_version.py <X.Y.Z>
"""

import re
import sys
from pathlib import Path

WORKSPACE_CRATES = ("starry-app", "starry-core", "starry-saver")


def replace_exact(pattern: str, repl: str, text: str, label: str, expected: int = 1) -> str:
    updated, count = re.subn(pattern, repl, text, flags=re.MULTILINE)
    if count != expected:
        raise RuntimeError(f"{label}: expected {expected} match(es), found {count}")
    return updated


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit("Usage: set_version.py <X.Y.Z>")
    version = sys.argv[1].strip()
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise SystemExit(f"Invalid X.Y.Z version: {version!r}")

    starry_rs = Path(__file__).resolve().parent.parent

    cargo_toml = starry_rs / "Cargo.toml"
    text = cargo_toml.read_text(encoding="utf-8")
    updated = replace_exact(
        r'(\[workspace\.package\]\r?\nversion\s*=\s*")[^"]+(")',
        rf"\g<1>{version}\g<2>",
        text,
        str(cargo_toml),
    )
    cargo_toml.write_text(updated, encoding="utf-8", newline="")

    cargo_lock = starry_rs / "Cargo.lock"
    lock_text = cargo_lock.read_text(encoding="utf-8")
    for crate in WORKSPACE_CRATES:
        lock_text = replace_exact(
            rf'(\[\[package\]\]\r?\nname\s*=\s*"{re.escape(crate)}"\r?\nversion\s*=\s*")[^"]+(")',
            rf"\g<1>{version}\g<2>",
            lock_text,
            f"{cargo_lock} ({crate})",
        )
    cargo_lock.write_text(lock_text, encoding="utf-8", newline="")

    info_plist = starry_rs / "starry-saver-osx" / "Info.plist"
    plist_text = info_plist.read_text(encoding="utf-8")
    plist_updated = replace_exact(
        r"(<key>CFBundleShortVersionString</key>\r?\n\s*<string>)[^<]+(</string>)",
        rf"\g<1>{version}\g<2>",
        plist_text,
        str(info_plist),
    )
    info_plist.write_text(plist_updated, encoding="utf-8", newline="")

    print(f"Updated version to {version} in Cargo.toml, Cargo.lock, and Info.plist")


if __name__ == "__main__":
    main()
