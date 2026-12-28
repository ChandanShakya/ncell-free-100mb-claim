# Ncell Daily Free 100MB Claim — Blood (GUI + TUI) ⚠️ EXPERIMENTAL

Claim-only tool for Ncell's daily free Rs. 0 / 100MB pack, written in
[Blood](https://github.com/anomalyco/blood), Anomaly's new systems
language (the team behind OpenCode).

> **⚠️ EXPERIMENTAL — read this first.** Blood is **early pre-alpha**:
> no backward compatibility before 1.0, its ownership checker has
> known gaps, and its cryptography/TLS are **unaudited**. This version
> is for trying the language, not for trusting with anything beyond
> the same OTP login the other versions do. Prefer Rust/Go/Python for
> daily use. To avoid Blood's unaudited TLS, HTTPS here goes through
> the **system `curl` binary** (audited OS TLS; request body and
> Authorization header via 0600 temp files, never argv) — so `curl`
> must be installed (it ships with Windows 10+, macOS, and most Linux).

**Unofficial.** Not affiliated with Ncell. Use at your own risk; the
API can change or stop working at any time.

> **One-session warning:** Ncell allows one session per number. Logging
> in here logs your phone app out, and logging back into the app kills
> this tool's tokens. Pick one: this tool OR the app, per number.

## Layout

```
blood/
  workspace.blood     toolchain pinned to 0.0.25
  core/               claim.core — matcher, state, API, history, notify
  gui/                claim.gui — native window (pkg/ui), EN/नेपाली
  tui/                claim.tui — line-menu terminal UI + headless/cron
  package.lock        pinned Blood package deps (ui)
```

Same behavior as the other versions: OTP login, strict matcher
(explicit Rs. 0, exactly 1 day, exactly 100MB; a tie or conflicting MB
amount claims nothing; missing/blank price never qualifies), check/
claim, auto-claim watch every 30 min until claimed today,
multi-account with labels + claim-all, local claim history (Nepal
time, masked number, never tokens/OTP), desktop notifications
(`notify-send` / PowerShell toast / `osascript`, silent degrade), and
full logout (logout active / remove account / logout-all
delete-all-data with confirmation).

Differences from Rust/Go/Python, honestly:

- **GUI close = quit.** `ui.app.run` has no close-window hook, so
  there is no Quit/Keep-running-in-background dialog, no
  remember-choice, and no tray. Watch runs only while the window is
  open; use the TUI `--watch` headless mode for unattended
  auto-claim. `--quit` exists only to say there is nothing to stop.
- **GUI is dark-only** (ui.app standard window), and on Linux it
  needs the wgpu-native v29 renderer installed in `/usr/local`
  (headers + `libwgpu_native.so`, rpath `/usr/local/lib`) plus a
  Vulkan driver at runtime — the release binary depends on that
  external library. macOS uses Metal, no extra library.
- **TUI is a line menu** (same keys as the Python fallback), not a
  full-screen curses UI. OTP entry does not echo.
- **Windows is not built**: Blood's Windows support is experimental
  (needs Clang + lld-link + MSVC Build Tools), so releases ship
  Blood for Linux amd64 and macOS arm64 only.

## Build / run

Install Blood (Linux x86-64 / macOS 15+ Apple Silicon), then:

```sh
export PATH="$HOME/.blood/bin:$PATH"
cd blood
blood check && blood test
blood build claim.tui.main -o ncell-claim-blood-tui
blood build claim.gui.main -o ncell-claim-blood-gui   # Linux: wgpu-native v29 in /usr/local
./ncell-claim-blood-tui --self-test
./ncell-claim-blood-gui --self-test
```

Linux GUI build deps (Debian/Ubuntu): Clang 19+,
`libwayland-dev libxcb1-dev libxcb-randr0-dev libxkbcommon-dev
libfreetype-dev libharfbuzz-dev libfontconfig-dev`, plus wgpu-native
v29 in `/usr/local` (see CI workflow for the exact steps).

## Flags

TUI: `--dry-run --login --force --watch --self-test --state PATH`.
GUI: `--dry-run --force --self-test --state PATH` (`--quit` is a
no-op message, see above).

TUI headless/cron: with stdin not a TTY (or `--watch`) it claims for
all accounts and exits — `0` claimed/already, `2` pack not in catalog
or tied, `3` login needed, `1` other error.

## State

Same state file as the other versions (mode `0600` on Unix):
Linux `~/.local/state/ncell-free-100mb/state.json`, macOS
`~/Library/Application Support/ncell-free-100mb/state.json`.
Override with `NCELL_CLAIM_STATE` or `--state`. `history.jsonl` sits
beside it. Never commit or share the state file.

## Tests

```sh
cd blood && blood check && blood test
./ncell-claim-blood-tui --self-test   # 25 checks + 14 shared fixtures
# Mock-server E2E (OTP 123456), from repo root:
python3 shared/mock-server/mock_ncell.py --scenario pack
NCELL_CLAIM_BASE_URL=http://127.0.0.1:8799 ./blood/ncell-claim-blood-tui
```

No test logs in to a real account or claims a real pack.
