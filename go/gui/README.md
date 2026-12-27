# Go GUI (native window, Gio)

Native desktop window built with [Gio](https://gioui.org) (`gioui.org`
v0.10.3). **No browser, no HTTP server, no bound TCP port.** The only
socket is a Unix-domain instance socket (`state.json.sock`, beside the
state file) so relaunching the binary reopens the running app and
`--quit` can stop it. Claim-only: OTP login, check/claim free 100MB,
multi-account + claim-all, auto-claim watch (30 min), history,
notifications, English/नेपाली toggle, full logout.

Why Gio: pure-Go immediate-mode GUI, one codebase for
Linux/Windows/macOS, small fixed window, system fonts (with a
Devanagari face for नेपाली) and light/dark palettes. It built and ran
in the dev VM after installing the Linux dev libraries below, so no
fallback toolkit was needed.

## Run

Linux first:

```bash
chmod +x ncell-claim-go-gui-linux-amd64
./ncell-claim-go-gui-linux-amd64
```

Windows: double-click `ncell-claim-go-gui-windows-amd64.exe` (built
with `-ldflags "-H=windowsgui"`, so no console window stays open;
SmartScreen may warn on the unsigned binary: More info → Run anyway).
CLI flags still work from a terminal, they just print nothing to a
console the GUI build doesn't have — use the TUI binary for terminal
output on Windows.

macOS: `chmod +x ncell-claim-go-gui-darwin-arm64`, run it. Unsigned:
right-click → Open, or `xattr -d com.apple.quarantine <file>`.

## How to stop it

- **Quit button** (bottom-right) — stops everything, including watch.
- **Close the window** — asks first (default): *Keep running in
  background* / *Quit* / *Cancel*, with a "Remember my choice"
  checkbox. The choice is saved in `settings.json` beside the state
  file and can be changed any time in the in-app Settings panel
  (Ask every time / Quit / Keep in background).
- **Background mode**: the window closes but the process and the
  auto-claim watch keep running (watch is switched on if an account
  is logged in), and a desktop notification says so. Gio has no
  system-tray API, so there is no tray icon: **relaunch the binary to
  reopen the window**, or run it with **`--quit`** to stop the
  background instance. Relaunching while the window is already open
  just raises the existing window — a second copy never races token
  rotation.

## Logout

Footer → Logout: *Logout (delete tokens)*, *Remove this account*, or
*Logout all / delete all saved data* (confirmation dialog; claim
history is deleted only if you also tick "Also delete claim
history"). Per-account Remove also lives in the Accounts panel.

## Flags

`--dry-run --login --force --watch --claim-all` run in the terminal
instead of opening the window; `--self-test` runs offline checks;
`--quit` stops a running instance; `--state <path>` overrides the
state file. (The old web GUI's `--port`/`--no-browser` are gone.)

State: `~/.local/state/ncell-free-100mb/state.json` on Linux, OS
config dir elsewhere; override with `NCELL_CLAIM_STATE`.
`settings.json` (close behavior, language, theme) sits beside it.

## Build from source

Needs Go ≥ 1.24. The GUI uses cgo on Linux/macOS; Windows
cross-compiles with `CGO_ENABLED=0`.

Linux build deps (Debian/Ubuntu):

```bash
sudo apt install gcc pkg-config libwayland-dev libx11-dev \
  libx11-xcb-dev libxkbcommon-x11-dev libgles2-mesa-dev \
  libegl1-mesa-dev libffi-dev libxcursor-dev libvulkan-dev
```

```bash
cd go
go vet ./... && go test ./...
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-gui ./gui
# Windows (no console window):
GOOS=windows GOARCH=amd64 CGO_ENABLED=0 \
  go build -trimpath -ldflags="-s -w -H=windowsgui" \
  -o ncell-claim-go-gui.exe ./gui
# macOS: build on a Mac (cgo/Cocoa); GOOS=darwin cross-compile does not work:
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-gui ./gui
```

Runtime on Linux needs the usual X11/Wayland + EGL/GLES libraries
(present on any desktop install) and a font with Devanagari for
नेपाली (Noto Sans Devanagari recommended; falls back to bundled Go
fonts otherwise).

Sizes (stripped, `-trimpath -ldflags="-s -w"`): Linux amd64 GUI
≈14.5 MB. See ../README.md for the full table.

Warning: one session per number — logging in logs your phone app out.
Unofficial tool, not affiliated with Ncell.
