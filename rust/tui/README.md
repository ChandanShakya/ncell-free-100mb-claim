# ncell-claim-tui

Terminal UI for the claim-only Ncell daily free 100MB tool. See
[`../README.md`](../README.md) for build instructions, warnings and the
unofficial disclaimer.

Line-based menu (no TUI framework — small binary, works over SSH, no
system libraries): check/claim the active account, claim all accounts,
switch account, add/re-login account with OTP and label (OTP echo is
hidden on a real terminal), view claim history, toggle
watch/auto-claim (every 30 min until claimed, only while running).

Logout, three strengths:

- `8` Log out active account — delete its saved tokens (number, label
  and claimed-today record stay).
- `9` Remove active account — forget the number entirely
  (confirmation; claim history kept).
- `10` Logout all / delete all saved data — every account and token
  deleted, state file removed (type `DELETE` to confirm; claim
  history deleted only if separately confirmed).

With non-terminal stdin (cron) it runs one claim-all pass and exits:
0 claimed/already/dry-run match, 2 pack not found or tie, 3 login
needed, 1 other error.

Flags: `--dry-run`, `--login`, `--force`, `--watch`, `--state PATH`,
`--self-test`.

**Warning: Ncell allows one session per number — logging in here logs
your phone app out.**
