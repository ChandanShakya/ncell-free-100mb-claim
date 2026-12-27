# Ncell Daily Free 100MB Claim — Rust versions

Claim-only tool for Ncell's daily free Rs. 0 / 100MB pack. Two binaries
share one core crate:

- **`gui/`** (`ncell-claim-gui`) — native desktop window (egui/eframe).
  No browser, no local web server, no bound port. One column, one
  primary Claim button, status line on top, accounts/history/logout/
  settings in a small footer. Light/dark follows the OS,
  English/नेपाली toggle.
- **`tui/`** (`ncell-claim-tui`) — line-based terminal UI (menu/prompts,
  OTP echo hidden), plus a cron-friendly one-shot mode when stdin is
  not a terminal.
- **`core/`** (`ncell-claim-core`) — shared API client, strict pack
  matcher, multi-account state, claim history, notifications.

Claim-only means claim-only: no balance, no pack browsing, nothing else.
It logs in with OTP, finds the one pack that is explicitly Rs. 0,
exactly 1 day / 24 hours, and exactly 100MB (a tie between two packs
claims nothing), and subscribes exactly once — subscribe is never
auto-retried.

> **Warning: Ncell allows one session per number.** Logging in here logs
> your phone app out, and logging back into the app kills this tool's
> tokens. Pick one: this tool OR the app, not both. (Verified 2026-12-27.)

> **Unofficial.** Not affiliated with or endorsed by Ncell. It talks to
> the same API as the Ncell app; Ncell can change or block it at any
> time. Use at your own risk. Never share your state file or OTP.

## Features

- **Multi-account**: several numbers with labels (e.g. "Mom"), each with
  its own tokens and claimed-today record. Switch account, or
  **claim all** sequentially with per-number results.
- **Watch / auto-claim**: check every 30 minutes until claimed today,
  then stop. GUI toggle, TUI menu toggle, or `--watch` flag. Only works
  while the program is running.
- **Claim history**: append-only local log (`claim-history.jsonl` next
  to the state file): Nepal date/time, masked number, result, pack
  name. No tokens, no OTPs. Viewable in GUI and TUI.
- **Desktop notifications** on claimed/failed: `notify-send` (Linux),
  PowerShell toast (Windows), `osascript` (macOS). Degrades silently;
  disable with `NCELL_CLAIM_NO_NOTIFY=1`.
- **Claimed-today memory** (Nepal date, UTC+05:45): later runs are
  no-ops. `--force` ignores the local record.
- **One process at a time**: a file lock prevents GUI/TUI runs from
  racing token rotation. Relaunching the GUI reopens the running one.
- **Full logout**, three strengths in both GUI and TUI:
  1. *Log out* — delete the active account's tokens (number, label and
     claimed-today record stay, so re-login can't double-claim).
  2. *Remove account* — forget the number entirely (with confirmation).
  3. *Logout all / delete all saved data* — every account and token
     deleted, state file removed (with confirmation; claim history is
     deleted only if you separately confirm it; app settings are kept).

## GUI: closing, background, tray

Closing the GUI window asks **Quit / Keep running in background /
Cancel**, with a *remember my choice* checkbox (persisted in
`settings.json` next to the state file; default is to ask every time;
change it later in Settings). The Quit button and tray Quit always
quit directly and stop everything, including watch.

*Keep running in background* hides the window and watch/auto-claim
continues:

- **Linux**: system tray via StatusNotifierItem over D-Bus (pure Rust,
  no GTK/AppIndicator libraries). Needs a desktop that shows tray
  icons — KDE/XFCE/etc. natively, GNOME with an AppIndicator
  extension. Menu: Open / Claim now / Watch on-off / Quit; left-click
  reopens. X11 and Wayland both supported (on Wayland, raising the
  window from the tray may need the compositor's cooperation).
- **Windows / macOS**: native tray icon with the same menu; the GUI
  binary has no console window in release builds.
- **No tray available** (e.g. stock GNOME, no D-Bus session): the
  process still keeps running and shows a notification. Relaunching
  the binary reopens the window; `ncell-claim-gui --quit` stops it.
  Relaunch/`--quit` talk to the running instance through a
  `gui-command.json` file next to the state file — no socket, no port.

## Build from source

Needs a stable Rust toolchain (https://rustup.rs). Linux first:

```sh
cd rust
cargo build --release --workspace
./target/release/ncell-claim-gui --self-test
./target/release/ncell-claim-tui --self-test
```

The TUI and core need no system libraries. The GUI links OpenGL and
the display-server client libraries; on Debian/Ubuntu install the
build dependencies once:

```sh
sudo apt install pkg-config libgl1-mesa-dev libxkbcommon-dev \
  libwayland-dev libx11-dev libxcb1-dev
```

(Runtime only needs the matching shared libraries, present on any
desktop install: `libgl1 libxkbcommon0 libwayland-client0 libx11-6`.)

Windows (PowerShell, MSVC toolchain) and macOS build the same
`cargo build --release --workspace`; binaries land in
`target\release\` / `target/release/`. No extra system dependencies
there.

Run the tests (offline; includes the shared matcher fixtures in
`../shared/matcher-fixtures.json` and the logout tests):

```sh
cargo test --workspace
```

Offline end-to-end against the mock API (`../shared/mock-server`,
OTP `123456`):

```sh
python3 ../shared/mock-server/mock_ncell.py --port 8799 --scenario pack &
NCELL_CLAIM_BASE_URL=http://127.0.0.1:8799 ./target/release/ncell-claim-tui --login
```

`NCELL_CLAIM_BASE_URL` is for mock testing only — never point it at a
server you do not control, because OTPs and tokens go wherever it says.

## Usage

First run (interactive; prompts for number + OTP, then only *shows* the
matched pack):

```sh
./target/release/ncell-claim-tui --dry-run   # or start the GUI and press Check
```

Claim for real: run the GUI and press **Claim**, use the TUI menu, or
let watch mode do it:

```sh
./target/release/ncell-claim-gui --watch     # GUI + auto-claim
./target/release/ncell-claim-tui --watch     # terminal watch loop
```

The pack usually appears later in the day, not in the morning catalog.
For cron, the TUI binary with non-terminal stdin runs one claim-all
pass and exits (0 claimed/already/dry-run match, 2 pack not found or
tie, 3 login needed, 1 other error):

```cron
0 13,15,17 * * * /path/to/ncell-claim-tui >> ~/ncell-claim.log 2>&1
```

Flags (both binaries): `--dry-run` (check only, never subscribe),
`--login` (force a fresh OTP login), `--force` (ignore claimed-today),
`--watch`, `--self-test` (offline checks, nonzero exit on failure),
`--state PATH`. GUI also: `--quit` (stop a background instance).

## State file

Tokens live locally, mode `0600` on Unix, written atomically:

- Linux: `$XDG_STATE_HOME/ncell-free-100mb/state.json`
  (default `~/.local/state/ncell-free-100mb/state.json`)
- macOS: `~/Library/Application Support/ncell-free-100mb/state.json`
- Windows: `%APPDATA%\ncell-free-100mb\state.json`

Override with `NCELL_CLAIM_STATE=/path/to/state.json` or `--state`.
Next to it: `claim-history.jsonl`, GUI `settings.json` (language,
close behaviour) and the transient `gui-command.json`. The legacy
single-account state file from the Python script is read and migrated
to the multi-account shape on first save.

## Dependencies (and why only these)

Core + TUI:

| Crate | Why |
|---|---|
| `serde_json` | All API payloads are handled as `serde_json::Value` — no derive macros, no schema structs to drift from the real API shapes. |
| `ureq` 2 | Small blocking HTTPS client. No tokio/async runtime. TLS: rustls with bundled webpki roots on Linux/macOS (pure Rust, no system OpenSSL); Schannel via native-tls on Windows so CI needs no ring/NASM toolchain. |

GUI only (pinned exactly in `gui/Cargo.toml`, transitive tree in
`Cargo.lock`):

| Crate | Why |
|---|---|
| `eframe` 0.38.1 (egui, **glow** backend, no wgpu) | Native window on Linux/Windows/macOS from one codebase. `default_fonts` for the bundled Latin font, `system_fonts` to load a system font on demand for Devanagari (नेपाली), `clipboard` to paste OTP/number, `x11`+`wayland` for both Linux display servers. |
| `tray-icon` 0.29.0 (Linux: `ksni` backend) | System tray for background mode. Native tray on Windows/macOS; StatusNotifierItem over D-Bus on Linux, pure Rust — the GTK/AppIndicator backend is deliberately not used. |

Everything else is std: the TUI, date arithmetic (fixed UTC+05:45, no
chrono), randomness (`/dev/urandom` / `BCryptGenRandom`), file locking
(`flock` / `LockFileEx`), hidden OTP echo (termios / console mode),
and notifications via platform commands.

Release profile is size-tuned (`opt-level = "z"`, LTO, stripped).
Linux x86_64 sizes at time of writing: GUI 8,922,888 bytes (8.5 MiB), TUI 1,869,200 bytes (1.8 MiB).

## Notes

- Nepali toggle covers GUI labels; status messages from the core stay
  English. Devanagari glyphs come from a system font; if none is
  installed the Nepali labels may show as boxes (install e.g.
  `fonts-noto-core` on Debian/Ubuntu). egui does no complex text
  shaping, so some matras may sit slightly off — readable, not
  typeset.
- Quitting while a network call is in flight lets that call finish
  first (25s timeout) so a token rotation or claim is not cut in half.
