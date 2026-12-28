# Blood GUI ⚠️ EXPERIMENTAL

Native window via Blood's `pkg/ui` (GPU: Vulkan/wgpu on Linux, Metal
on macOS) — no browser, no local server, no listening port. One
column, minimal: status at top, one primary Claim button, secondary
actions below. English/नेपाली toggle. Dark theme only.

Blood is early pre-alpha; see `../README.md` before trusting this
version. HTTPS goes through the system `curl` (audited OS TLS), not
Blood's unaudited TLS.

```sh
blood build claim.gui.main -o ncell-claim-blood-gui
./ncell-claim-blood-gui [--dry-run] [--force] [--self-test] [--state PATH]
```

Linux needs wgpu-native v29 in `/usr/local` (headers +
`libwgpu_native.so`) and a Vulkan driver at runtime.

## Stopping / background

Closing the window **quits** — `ui.app.run` has no close hook, so
there is no keep-running-in-background choice and no tray (unlike the
Rust/Go/Python GUIs). Watch/auto-claim runs while the window stays
open; for unattended watch use the Blood TUI `--watch` headless mode.
`--quit` only prints that there is no background instance.

Logout: logout active (delete tokens), remove account (press twice
to confirm), or logout all / delete all data (press twice; deletes
accounts, tokens, state and claim history).

See `../README.md` for the one-session warning and state locations.
Unofficial; not affiliated with Ncell.
