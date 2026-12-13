Starry Night screensaver for Windows
====================================

Graphical install (recommended, no admin needed):
  Run starry-night-<version>-windows-x64-install.exe from the release page.

Portable / PowerShell install (from this zip):
  Double-click install.cmd
  (or: powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1)

Both install per-user to %LOCALAPPDATA%\Programs\StarryNight and register
"Starry Night" in Windows Installed Apps (Add/Remove Programs).

The Screen Saver Settings dialog opens afterwards: set the wait time
there. "Settings..." opens a text file of options
(%APPDATA%\starry\config.toml); edits apply the next time it starts.

Try it without installing: right-click StarryNight.scr > Test.
Remove: uninstall via Windows Installed Apps (Add/Remove Programs),
or double-click uninstall.cmd.

This build is not code-signed, so SmartScreen may warn the first time.
