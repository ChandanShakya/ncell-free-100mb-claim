# Ncell Daily Free 100MB Claim — Python (GUI + TUI)

Claim-only tool for Ncell's daily free Rs. 0 / 100MB pack. No balance,
no pack browsing: OTP login → strict matcher (explicit Rs. 0, exactly
1 day, exactly 100MB; a tie or conflicting MB amount claims nothing) →
subscribe. No auto-retry of a claim.

**Unofficial.** Not affiliated with Ncell. Use at your own risk; the API
can change or stop working at any time.

> **One-session warning:** Ncell allows one session per number. Logging
> in here logs your phone app out, and logging back into the app kills
> this tool's tokens. Pick one: this tool OR the app, per number.

No dependencies: Python 3.9+ standard library only.

## Features

- Native GUI (Tkinter window) and TUI (curses, line-menu fallback)
  sharing `claim_core.py`. No browser, no local server.
- Full logout everywhere: logout active, remove account, and
  logout-all/delete-all-data with confirmation.
- Built binaries: `python-gui` / `python-tui` one-file PyInstaller
  builds per OS (see `build-binaries.py`); scripts remain for source
  runs.
- Multi-account: several numbers with labels, per-account tokens and
  claimed-today, switch account, claim-all sequentially with
  per-number results.
- Watch/auto-claim: check every 30 minutes until claimed today, then
  stop. GUI toggle, TUI toggle, or `--watch` flag.
- Claim history: local append-only `history.jsonl` beside the state
  file (Nepal date/time, masked number, result, pack name; never
  tokens or OTP), viewable in both UIs.
- Desktop notifications on claimed/failed: `notify-send` (Linux),
  PowerShell toast (Windows), `osascript` (macOS); silently skipped
  when unavailable.
- English/नेपाली toggle in the GUI.
- The pack usually appears later in the day, not in the morning
  catalog — watch mode or an afternoon run works best.

## Run

### Linux

```sh
python3 python/gui/ncell_claim_gui.py     # GUI: native window (needs python3-tk)
python3 python/tui/ncell_claim_tui.py     # TUI (curses)
```

### Windows

```powershell
py python\gui\ncell_claim_gui.py
py python\tui\ncell_claim_tui.py          # line-menu UI (no curses on Windows)
```

### macOS

```sh
python3 python/gui/ncell_claim_gui.py
python3 python/tui/ncell_claim_tui.py
```

First run: enter your number (and an optional label), request the OTP,
enter it, then **Check** (dry-run look) or **Claim**. Add more accounts
the same way; switch or claim-all from the account list.

## Flags (both UIs)

| Flag | Meaning |
|---|---|
| `--dry-run` | Check only; claiming disabled |
| `--login` | Require/do a fresh OTP login first |
| `--force` | Ignore the local already-claimed-today record |
| `--watch` | Auto-claim every 30 min until claimed today |
| `--self-test` | Offline matcher + shared-fixture checks, exit nonzero on failure |
| `--state PATH` | State file path override |

GUI only: `--quit` (stop a background instance), `--claim-now`
(tell a running instance to claim). Closing the GUI window asks Quit /
Keep running in background / Cancel with a remember-choice setting;
background keeps watch running, relaunching reopens the window
(Tkinter has no tray icon). A second GUI launch reopens the running
instance instead of starting another.

TUI headless/cron: with stdin not a TTY (or `--watch`) it claims for
all accounts and exits — `0` claimed/already, `2` pack not in catalog
or tied, `3` login needed, `1` other error.

```cron
0 13,15,17 * * * /usr/bin/python3 /path/to/python/tui/ncell_claim_tui.py >> ~/ncell-claim.log 2>&1
```

## State and locking

Tokens (mode `0600` where the OS supports it) live in:

- Linux: `~/.local/state/ncell-free-100mb/state.json` (`$XDG_STATE_HOME` respected)
- Windows: `%APPDATA%\ncell-free-100mb\state.json`
- macOS: `~/Library/Application Support/ncell-free-100mb/state.json`

Override with `NCELL_CLAIM_STATE=/path/state.json` or `--state`.
`history.jsonl` sits beside it. Never commit or share the state file.
A file lock (`fcntl` on Unix, `msvcrt` on Windows) stops simultaneous
runs from racing refresh-token rotation. Claimed-today uses the Nepal
date (Asia/Kathmandu, fixed UTC+05:45 fallback when tzdata is absent,
e.g. stock Windows Python).

Linux source runs need `python3-tk` for the GUI; the PyInstaller
binary bundles everything. Build binaries with
`python3 python/build-binaries.py [output-dir]` (needs PyInstaller;
build on each OS for that OS).

## Tests

```sh
python3 -m unittest discover -s python/tests -v
python3 python/gui/ncell_claim_gui.py --self-test
python3 python/tui/ncell_claim_tui.py --self-test
```

Tests are offline (shared matcher fixtures in
`../shared/matcher-fixtures.json`, subscribe-body checks, multi-account
state, history, lock, full logout, GUI settings). No test logs in or claims.
