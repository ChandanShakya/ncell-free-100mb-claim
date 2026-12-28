# FAQ

**Why did my phone app log out?**
Ncell allows one session per number. Logging in with these tools replaces
the app session; logging back into the app kills the tool's session. Pick
one: tool or app.

**It says the pack is not in the catalog. Is it broken?**
Probably not. The free 100MB pack usually appears later in the day, not in
the morning catalog. Use Check later, or turn on watch mode (checks every
30 minutes until claimed).

**Which version should I use?**
GUI if you want double-click; TUI if you live in a terminal. Go/Rust are
single binaries; Python needs Python 3.9+ installed. See the comparison
table in the top README.

**Windows SmartScreen / macOS Gatekeeper warns. Is it a virus?**
Binaries are unsigned, so both warn. Verify the SHA256SUMS from the release,
or build from source. macOS: right-click → Open, or
`xattr -d com.apple.quarantine <binary>`.

**Can it claim for my family too?**
Yes: add multiple numbers with labels, then Claim all. Each number needs
its own OTP login once, and each login logs that number's phone app out.

**Where are tokens stored?**
Locally in the state file (see each README). Delete via Logout in the tool,
or delete the state file. Never share it.

## How do I stop the GUI? What is background mode?

Closing the window asks: Quit completely, keep running in the
background, or Cancel — tick "remember my choice" to stop being asked
(changeable later in Settings where present). Background keeps
watch/auto-claim running. Rust shows a tray icon with Open / Claim
now / Watch / Quit. Go and Python toolkits have no tray API, so the
window just hides: relaunch the binary to reopen it, or run it with
`--quit` to stop it. The Quit button always quits completely.

## How do I log out fully?

Every version has logout (delete active account's tokens), remove
account, and logout-all/delete-all-data (all accounts, tokens and
state, with confirmation; claim-history deletion is asked separately).

## What is the Blood version? Should I use it?

[Blood](https://github.com/anomalyco/blood) is Anomaly's (OpenCode
team's) new systems language. It is **early pre-alpha**: no backward
compatibility before 1.0, known ownership-checker gaps, unaudited
crypto/TLS. The Blood GUI/TUI here is **EXPERIMENTAL** — for trying
the language. It avoids Blood's TLS by using the system `curl` for
HTTPS. Prefer Rust/Go/Python for daily use. Linux/macOS only; the
Linux GUI needs wgpu-native v29 in `/usr/local`, and closing it quits
(no background watch — use the Blood TUI `--watch` headless instead).
See `blood/README.md`.
