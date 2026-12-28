# ncell-free-100mb-claim

Claim Ncell's daily free Rs. 0 / 100MB data pack without opening the app.
**Claim-only** — no balance, no pack browsing, no full-app features.

Eight versions, same behavior: **Rust, Go, Python, Blood × GUI and TUI**.
Blood is Anomaly's early pre-alpha language — that version is
**EXPERIMENTAL** (see below); prefer Rust/Go/Python for daily use.

> **Warning:** Ncell allows **one session per number**. Logging in with any
> of these tools logs your phone app out, and logging back into the app
> kills the tool's session. Pick one. Never share your OTP or token/state
> file. Everything runs locally; OTP/tokens go only to Ncell.
>
> Unofficial tool, not affiliated with Ncell. The API can change or break
> anytime; use at your own risk.

## Which version?

| Version | Folder | GUI toolkit | Size (Linux amd64) | Best for |
|---|---|---|---|---|
| Rust GUI | `rust/gui` | egui (native window + tray) | 8,922,880 B | smallest GUI, tray menu |
| Rust TUI | `rust/tui` | — | 1,869,192 B | terminal, smallest overall |
| Python GUI | `python/gui` | Tkinter (native window) | 13,025,880 B binary | auditable source |
| Python TUI | `python/tui` | — | 8,446,920 B binary | auditable, cron |
| Go GUI | `go/gui` | Gio (native window) | 14,529,328 B | double-click |
| Go TUI | `go/tui` | — | 7,299,335 B | terminal/cron |
| Blood GUI ⚠️ | `blood/gui` | pkg/ui (native, GPU) | built in CI* | trying Blood |
| Blood TUI ⚠️ | `blood/tui` | — | 772,520 B | terminal/cron, smallest TUI |

All GUIs are native windows — no browser, no local web server. Python
binaries are PyInstaller one-file builds; Python source runs need
Python 3.9+ (plus `python3-tk` on Linux for the GUI).

⚠️ **Blood version is EXPERIMENTAL:** Blood is early pre-alpha (no
backward compatibility before 1.0, ownership-checker gaps, unaudited
crypto/TLS), so its HTTPS goes through the system `curl` (audited OS
TLS) instead. Linux/macOS only (no Windows build); the Linux GUI also
needs the wgpu-native v29 renderer in `/usr/local` at runtime
(*so its size excludes that external library). Closing the Blood GUI
quits — no background/tray mode; use its TUI `--watch` headless.
See [blood/README.md](blood/README.md).

![Rust GUI](docs/screenshots/rust-gui.png)
![Go GUI](docs/screenshots/go-gui.png)
![Python GUI](docs/screenshots/python-gui.png)

All versions: OTP login, strict free-pack matcher (explicit Rs. 0, exactly
1 day, exactly 100MB; a tie claims nothing), check/claim, auto-claim watch
(every 30 min until claimed today), multi-account with labels + claim-all,
local claim history, desktop notifications, English/नेपाली GUI toggle,
and full logout (logout active / remove account / logout-all delete-all-data).

Closing a GUI window asks **Quit**, **Keep running in background**
(watch/auto-claim continues), or Cancel, with a remember-my-choice
setting (default: ask every time). Rust has a real tray menu
(Open / Claim now / Watch / Quit); Go and Python have no tray API in
their toolkits, so background mode hides the window — relaunch the
binary to reopen it, or run it with `--quit` to stop it.

The pack usually appears later in the day, not in the morning catalog.
If it says "not in the catalog", try again later or turn on watch mode.
See [docs/FAQ.md](docs/FAQ.md).

## Linux (first)

Download a binary from Releases, or install:

```bash
chmod +x ncell-claim-rust-gui-linux-amd64
./ncell-claim-rust-gui-linux-amd64      # native window; close asks quit/background
# or from a repo checkout:
./scripts/install.sh rust-gui          # also: rust-tui, go-gui, go-tui, python-gui, python-tui, blood-gui, blood-tui
python3 python/gui/ncell_claim_gui.py  # Python GUI (needs python3-tk)
python3 python/tui/ncell_claim_tui.py  # Python TUI
```

## Windows

Download a `*-gui-windows-amd64.exe` (Rust, Go, or Python) and
double-click it. It opens a native window with no console behind it.
Unsigned binary: SmartScreen may warn (More info → Run anyway).
Verify `SHA256SUMS` from the release.

```powershell
.\scripts\install.ps1                  # or scripts\install.bat
py python\gui\ncell_claim_gui.py
```

## macOS

Download a `*-gui-darwin-arm64` binary (Rust, Go, Python, or Blood ⚠️), then:

```bash
chmod +x ncell-claim-rust-gui-darwin-arm64
./ncell-claim-rust-gui-darwin-arm64
```

Unsigned binary: Gatekeeper may block it. Right-click → Open, or
`xattr -d com.apple.quarantine ncell-claim-rust-gui-darwin-arm64`.
Verify `SHA256SUMS` from the release.

## Build from source

Linux GUI build deps (Debian/Ubuntu):

```bash
sudo apt install libwayland-dev libx11-dev libx11-xcb-dev \
  libxkbcommon-x11-dev libxkbcommon-dev libgles2-mesa-dev \
  libegl1-mesa-dev libgl1-mesa-dev libffi-dev libxcursor-dev \
  libvulkan-dev libxcb1-dev pkg-config python3-tk
```

```bash
# Go (Gio GUI)
cd go && go vet ./... && go test ./...
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-gui ./gui
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-tui ./tui
# Windows GUI, no console:
# GOOS=windows CGO_ENABLED=0 go build -ldflags="-s -w -H=windowsgui" -o go-gui.exe ./gui

# Rust (egui GUI)
cd rust && cargo test --workspace && cargo build --workspace --release

# Python (stdlib source; PyInstaller for binaries)
python3 -m unittest discover -s python/tests
python3 python/build-binaries.py dist   # needs PyInstaller; per-OS build

# Blood ⚠️ EXPERIMENTAL (toolchain 0.0.25; Linux GUI needs wgpu-native
# v29 in /usr/local — see blood/README.md)
cd blood && blood check && blood test
blood build claim.tui.main -o ncell-claim-blood-tui
blood build claim.gui.main -o ncell-claim-blood-gui
```

## Offline testing

`shared/matcher-fixtures.json` is the matcher spec every version must pass.
`shared/mock-server/` is a mock Ncell API (OTP `123456`) for end-to-end
tests without a real account:

```bash
python3 shared/mock-server/mock_ncell.py --scenario pack
NCELL_CLAIM_BASE_URL=http://127.0.0.1:8799 ./ncell-claim-go-tui --login
```

## Repo layout

```
rust/gui  rust/tui     Rust versions (shared core crate)
go/gui    go/tui       Go versions (internal/claim core)
python/gui python/tui  Python versions (claim_core.py)
blood/gui  blood/tui   Blood versions ⚠️ EXPERIMENTAL (core/)
shared/                matcher fixtures + mock Ncell API server
scripts/               install.sh / install.ps1 / install.bat
docs/FAQ.md            one-session logout, pack timing, SmartScreen…
```

CI tests all four languages on push/PR (including PyInstaller and
Blood binary self-tests). Pushing a `v*` tag builds Linux/Windows/macOS
GUI+TUI binaries for Rust, Go, and Python, plus Linux/macOS Blood
binaries (⚠️ experimental, no Windows), plus `SHA256SUMS`, and attaches
them to a GitHub Release.

MIT licensed. See [SECURITY.md](SECURITY.md) and
[CONTRIBUTING.md](CONTRIBUTING.md).
