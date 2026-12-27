# ncell-claim-gui

Native-window GUI for the claim-only Ncell daily free 100MB tool. See
[`../README.md`](../README.md) for build instructions (including Linux
GUI build dependencies), warnings and the unofficial disclaimer.

Double-click it (or run it): a small desktop window opens — no browser,
no local web server, no port. Status line on top, one primary
**Claim** button, Check / Claim all / watch toggle under it, and
Accounts / History / Settings / Quit in the footer. Logged out, it
shows the one-session warning, number + label, **Send OTP**, then the
OTP field and **Verify**. Light/dark follows the OS; English/नेपाली
toggle in the corner (persisted).

**How to stop it:** the Quit button, or close the window and choose
Quit. Closing asks *Quit / Keep running in background / Cancel* with
a *remember my choice* checkbox (default: ask every time; change it
in Settings). Background mode hides the window to the system tray
(menu: Open / Claim now / Watch on-off / Quit) and watch/auto-claim
keeps running. If your desktop has no tray (e.g. stock GNOME), it
still keeps running: relaunch the binary to reopen the window, or run
`ncell-claim-gui --quit` to stop it. Relaunching while it is already
running reopens the existing window instead of starting a second copy.

Accounts menu: switch account, add account (OTP), log out (delete
tokens), remove account, and logout all / delete all saved data
(confirmation; claim history only if separately confirmed).

Flags: `--dry-run` (Claim disabled), `--login` (fresh OTP required),
`--force`, `--watch` (start with watch on), `--state PATH`, `--quit`
(stop a background instance), `--self-test`.

**Warning: Ncell allows one session per number — logging in here logs
your phone app out.**
