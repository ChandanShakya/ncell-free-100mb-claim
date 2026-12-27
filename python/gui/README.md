# Python GUI

Native Tkinter window (stdlib only) — no browser, no local server.
One column, minimal: status at top, one primary Claim button,
secondary actions (history, add account, logout menu) in the footer.
English/नेपाली toggle.

```sh
python3 ncell_claim_gui.py [--dry-run] [--login] [--force] [--watch]
                           [--quit] [--claim-now] [--self-test]
```

Linux source runs need Tkinter: `sudo apt install python3-tk`
(Debian/Ubuntu). Windows/macOS Python installers include it.
The PyInstaller binary (`python-gui`) needs nothing installed.

## Stopping / background

Closing the window asks: **Quit**, **Keep running in background**, or
Cancel, with "Remember my choice" (saved in `gui-settings.json` beside
the state file; default is ask every time). Background mode hides the
window and keeps watch/auto-claim running. Tkinter has no system-tray
API, so there is no tray icon: relaunch the app to reopen the window,
or run it with `--quit` to stop it, `--claim-now` to claim immediately.
The Quit button in the footer always quits completely.

Logout menu: logout active account (delete tokens), remove account,
or **Logout all / delete all data** (all accounts + tokens + state,
with confirmation; claim history deletion asked separately).

See `../README.md` for the one-session warning and state locations.
Unofficial; not affiliated with Ncell.
