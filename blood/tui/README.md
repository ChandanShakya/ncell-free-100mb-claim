# Blood TUI ⚠️ EXPERIMENTAL

Line-menu terminal UI (same keys as the Python TUI fallback) plus a
headless/cron mode. Blood is early pre-alpha; see `../README.md`.
HTTPS goes through the system `curl` (audited OS TLS), not Blood's
unaudited TLS. OTP entry does not echo.

```sh
blood build claim.tui.main -o ncell-claim-blood-tui
./ncell-claim-blood-tui [--dry-run] [--login] [--force] [--watch]
                        [--self-test] [--state PATH]
```

Keys: `c` check, `Enter`/`k` claim, `A` claim all, `l` login/add,
`s` switch, `w` watch pass now, `h` history, `o` logout, `d` remove
account, `X` logout all/delete all data, `q` quit.

Headless: stdin not a TTY (or `--watch`) claims for all accounts and
exits — `0` claimed/already, `2` pack not found/tied, `3` login
needed, `1` other. `--watch` repeats every 30 minutes until all
accounts claimed today. The line UI has no background timer: `w`
runs one pass now; use `--watch` for unattended auto-claim.

See `../README.md` for the one-session warning and state locations.
Unofficial; not affiliated with Ncell.
