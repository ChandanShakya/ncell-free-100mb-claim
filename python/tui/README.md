# Python TUI

Terminal UI: curses on Linux/macOS, line-based menu fallback on
Windows (stdlib has no curses there) and anywhere curses is missing.

```sh
python3 ncell_claim_tui.py [--dry-run] [--login] [--force] [--watch]
                           [--self-test]
```

Keys: `c` check, `Enter`/`k` claim, `A` claim all, `l` login/add
account, `s` switch account, `w` watch toggle (30 min), `h` history,
`o` logout (delete tokens), `d` delete account,
`X` logout all / delete all data (confirmation; history
deletion asked separately), `q` quit.

Non-TTY stdin or `--watch` runs headless for cron. See `../README.md`
for the one-session warning, state locations, and exit codes.
Unofficial; not affiliated with Ncell.
