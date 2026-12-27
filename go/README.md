# Go versions

Two binaries from one core (`internal/claim`): `gui/` native-window GUI
([Gio](https://gioui.org) — no browser, no HTTP server, no bound TCP
port) and `tui/` terminal UI (stdlib only). Claim-only: OTP login,
check, claim, auto-claim watch (30 min), multi-account + claim-all,
history, desktop notifications, English/नेपाली toggle and full logout
in the GUI, light/dark theme following the OS where detectable.

## Linux

Download `ncell-claim-go-gui-linux-amd64` from Releases, then:

```bash
chmod +x ncell-claim-go-gui-linux-amd64
./ncell-claim-go-gui-linux-amd64
```

Or `./scripts/install.sh go-gui` from the repo root. A native window
opens; nothing opens in your browser. To stop it: the Quit button, or
close the window and choose Quit. Closing asks by default — Quit /
Keep running in background / Cancel, with "Remember my choice" saved
in `settings.json` beside the state file (changeable in the in-app
Settings panel). In background mode the window closes but watch keeps
running; relaunch the binary to reopen the window, or run it with
`--quit` to stop it. (Gio has no system-tray API, so there is no tray
icon.)

## Windows

Download `ncell-claim-go-gui-windows-amd64.exe` and double-click it.
It is built with `-ldflags "-H=windowsgui"`, so no console window
stays open. Unsigned binary: SmartScreen may warn (More info → Run
anyway). Or run `scripts\install.bat`. Same close/background behavior
as Linux; use the TUI binary for terminal output.

## macOS

Download `ncell-claim-go-gui-darwin-arm64`, `chmod +x`, run it.
Unsigned: Gatekeeper may block; right-click → Open, or
`xattr -d com.apple.quarantine ncell-claim-go-gui-darwin-arm64`.

## Logout

GUI footer → Logout: logout (delete tokens), remove account, or
*Logout all / delete all saved data* with a confirmation dialog
(history deleted only if you tick the separate history checkbox).
TUI menu item 10 does the same with typed confirmations.

## Build from source

Needs Go ≥ 1.24 (Gio v0.10.3). GUI uses cgo on Linux/macOS; Windows
GUI and all TUI builds cross-compile with `CGO_ENABLED=0`. macOS GUI
must be built on a Mac.

Linux GUI build deps (Debian/Ubuntu):

```bash
sudo apt install gcc pkg-config libwayland-dev libx11-dev \
  libx11-xcb-dev libxkbcommon-x11-dev libgles2-mesa-dev \
  libegl1-mesa-dev libffi-dev libxcursor-dev libvulkan-dev
```

```bash
cd go
go vet ./... && go test ./...
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-gui ./gui
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-tui ./tui
# Windows GUI, no console window:
GOOS=windows GOARCH=amd64 CGO_ENABLED=0 \
  go build -trimpath -ldflags="-s -w -H=windowsgui" \
  -o ncell-claim-go-gui.exe ./gui
```

Binary sizes (stripped, `-trimpath -ldflags="-s -w"`):

| Binary | Size |
|---|---|
| GUI Linux amd64 | 14,529,328 B (≈14.5 MB) |
| GUI Windows amd64 | 13,971,968 B (≈14.0 MB) |
| TUI Linux amd64 | 7,299,335 B (≈7.3 MB) |
| TUI Windows amd64 | 7,468,544 B (≈7.5 MB) |
| TUI macOS arm64 | 6,843,826 B (≈6.8 MB) |

Flags (both binaries): `--dry-run --login --force --watch
--claim-all --self-test --quit --state`. The GUI's old web flags
`--port`/`--no-browser` are removed. State file:
`~/.local/state/ncell-free-100mb/state.json` on Linux, OS config dir
elsewhere; override with `NCELL_CLAIM_STATE`. `settings.json` (close
behavior, language, theme) sits beside it. Offline mock testing:
`NCELL_CLAIM_BASE_URL=http://127.0.0.1:8799` with
`shared/mock-server/`.

Warning: one session per number — logging in logs your phone app out.
Unofficial tool, not affiliated with Ncell.
