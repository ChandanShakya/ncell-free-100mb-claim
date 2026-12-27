# Go TUI

Terminal menu UI over the same core (`../internal/claim`) as the GUI.
Claim-only: OTP login, check/claim free 100MB, multi-account +
claim-all, auto-claim watch (30 min), history, notifications, full
logout. Stdlib only — no GUI libraries, runs anywhere a terminal does.

## Run

Linux first:

```bash
chmod +x ncell-claim-go-tui-linux-amd64
./ncell-claim-go-tui-linux-amd64
```

Windows: run `ncell-claim-go-tui-windows-amd64.exe` from a terminal
(SmartScreen may warn on the unsigned binary: More info → Run anyway).
macOS: `chmod +x ncell-claim-go-tui-darwin-arm64`, run it (unsigned:
right-click → Open, or `xattr -d com.apple.quarantine <file>`).

Menu: login, check, claim, claim-all, switch account, watch toggle,
history, logout (delete tokens), remove account, and
*Logout all / delete all saved data* (type `yes` to confirm; history
is deleted only if you answer `y` to the separate history prompt).
Quit with `0` or Ctrl+C — that stops everything, including watch.
There is no background mode in the TUI; use the GUI for that.

## Flags

`--dry-run --login --force --watch --claim-all` do one terminal action
and exit (watch blocks until claimed); `--self-test` runs offline
checks; `--quit` stops a running GUI instance; `--state <path>`
overrides the state file.

State: `~/.local/state/ncell-free-100mb/state.json` on Linux, OS
config dir elsewhere; override with `NCELL_CLAIM_STATE`.

## Build from source

Needs Go ≥ 1.24. No cgo, cross-compiles anywhere:

```bash
cd go
go vet ./... && go test ./...
go build -trimpath -ldflags="-s -w" -o ncell-claim-go-tui ./tui
GOOS=windows GOARCH=amd64 CGO_ENABLED=0 \
  go build -trimpath -ldflags="-s -w" -o ncell-claim-go-tui.exe ./tui
GOOS=darwin GOARCH=arm64 CGO_ENABLED=0 \
  go build -trimpath -ldflags="-s -w" -o ncell-claim-go-tui-darwin ./tui
```

Size (stripped): Linux amd64 ≈7.3 MB. See ../README.md.

Warning: one session per number — logging in logs your phone app out.
Unofficial tool, not affiliated with Ncell.
