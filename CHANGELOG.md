# Changelog

## Unreleased
- Blood GUI + TUI (⚠️ EXPERIMENTAL, early pre-alpha language): same
  claim behavior, HTTPS via system curl (audited OS TLS, not Blood's
  unaudited TLS); Linux/macOS only, GUI close quits (no background).
  Build both with `scripts/build-blood.sh [gui|cli|both] [output-dir]`.
- Native window GUIs (Rust egui, Go Gio, Python Tkinter) replacing the
  browser-opening local-web GUIs; minimal one-column design.
- Close window asks Quit / Keep running in background / Cancel with a
  remember-my-choice setting; Rust tray menu, Go/Python relaunch-to-reopen
  plus `--quit`.
- Full logout everywhere: logout active, remove account, logout-all /
  delete-all-data with confirmation.
- Python GUI/TUI ship as PyInstaller one-file binaries in releases.
- Initial six versions: Rust, Go, Python × GUI and TUI.
- Claim-only: OTP login, strict free-pack matcher, check/claim, watch mode,
  multi-account with claim-all, local claim history, desktop notifications.
- Shared matcher fixtures and mock Ncell API server for offline tests.
- CI for all four languages; release workflow for Linux/Windows/macOS.
