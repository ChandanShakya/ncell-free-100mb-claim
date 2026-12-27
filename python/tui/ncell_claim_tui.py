#!/usr/bin/env python3
"""Terminal UI for the Ncell daily free 100MB claim tool (claim-only).

Uses curses where available (Linux/macOS) and a line-based menu
elsewhere -- Windows Python has no curses in the stdlib, so the fallback
is the Windows UI. Stdlib only, Python 3.9+.

WARNING: Ncell allows one session per number; OTP login here logs your
phone app out. Unofficial; not affiliated with Ncell.

Non-interactive use (cron): when stdin is not a TTY, or with --watch,
it runs headless: check/claim once (or every 30 min with --watch until
claimed today) for all accounts. Exit codes: 0 claimed/already/dry-run
match, 2 pack not found or tied, 3 login needed, 1 other error.
"""

import argparse
import getpass
import sys
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import claim_core as core  # noqa: E402


class Tui:
    def __init__(self, state_path, dry_run=False, force=False):
        self.state_path = state_path
        self.dry_run = dry_run
        self.force = force
        self.watch_enabled = False
        self._watch_stop = threading.Event()
        self._watch_thread = None
        self.messages = []

    def load_store(self):
        return core.AccountStore.load(self.state_path)

    def run_locked(self, fn):
        with core.FileLock(self.state_path):
            return fn(self.load_store())

    def say(self, message):
        self.messages.append(message)
        self.messages = self.messages[-20:]
        print(message)

    # -- actions (shared by curses and line UI) ---------------------------
    def login(self, ask, ask_secret):
        """ask(prompt)->str, ask_secret(prompt)->str."""
        self.say(core.ONE_SESSION_WARNING)
        store = self.load_store()
        active = store.active()
        default = f" [{active.msisdn}]" if active else ""
        entered = ask(f"Ncell number{default}: ").strip() or (active.msisdn if active else "")
        msisdn = core.normalize_msisdn(entered)
        existing = store.get(msisdn)
        label = existing.label if existing else ask("Label (optional, e.g. Mom): ").strip()[:40]

        def request(store):
            account = store.ensure(msisdn, label)
            core.request_otp(account, msisdn)
            store.save()
        self.run_locked(request)
        otp = ask_secret(f"OTP sent to {core.mask_msisdn(msisdn)}: ")

        def validate(store):
            account = store.get(msisdn)
            core.validate_otp(account, otp)
            store.active_msisdn = msisdn
            store.save()
            return account.display_name
        self.say(f"Logged in as {self.run_locked(validate)}.")

    def check_or_claim(self, dry):
        def fn(store):
            account = store.active()
            if account is None:
                raise core.LoginNeeded("No account yet. Log in with OTP first (l).")
            return core.check_and_claim(
                account, dry_run=dry or self.dry_run, force=self.force,
                notify_result=not (dry or self.dry_run))
        self.say(self.run_locked(fn)["message"])

    def claim_all(self):
        if self.dry_run:
            raise core.ClaimError("Dry-run mode: claiming is disabled.")

        def fn(store):
            if not store.accounts:
                raise core.LoginNeeded("No accounts yet. Log in with OTP first (l).")
            return core.claim_all(store, force=self.force, notify_result=True)
        for result in self.run_locked(fn):
            self.say(result["message"])

    def switch(self, ask):
        store = self.load_store()
        if not store.accounts:
            self.say("No accounts yet.")
            return
        for i, account in enumerate(store.accounts, 1):
            marker = "*" if account.msisdn == store.active_msisdn else " "
            self.say(f"{marker} {i}. {account.display_name}"
                     f"  {'logged in' if account.logged_in else 'not logged in'}"
                     f"  {'claimed today' if account.claimed_today() else 'not claimed today'}")
        choice = ask("Switch to number: ").strip()
        if not choice.isdigit() or not (1 <= int(choice) <= len(store.accounts)):
            self.say("Cancelled.")
            return
        msisdn = store.accounts[int(choice) - 1].msisdn
        account = self.run_locked(lambda s: s.set_active(msisdn))
        self.say(f"Active account: {account.display_name}")

    def history(self):
        entries = core.read_history(self.state_path, limit=30)
        if not entries:
            self.say("No claim history yet.")
        for entry in entries:
            label = f"{entry.get('label')} " if entry.get("label") else ""
            pack = f"  {entry['pack']}" if entry.get("pack") else ""
            self.say(f"{entry.get('time','')}  {label}{entry.get('number','')}"
                     f"  {entry.get('result','')}{pack}")

    def logout(self, delete=False):
        def fn(store):
            account = store.active()
            if account is None:
                raise core.ClaimError("No account selected.")
            name = account.display_name
            if delete:
                core.delete_state(account)
                return f"Deleted {name}."
            core.logout(account)
            return f"Tokens deleted for {name}."
        self.say(self.run_locked(fn))

    def logout_all(self, ask):
        store = self.load_store()
        if not store.accounts:
            self.say("No saved accounts or data.")
            return
        if ask(f"Logout ALL {len(store.accounts)} account(s) and delete all "
               "saved tokens/state? [y/N] ").strip().lower() != "y":
            self.say("Cancelled.")
            return
        include_history = ask(
            "Also delete claim history? [y/N] ").strip().lower() == "y"
        self.set_watch(False)
        count = self.run_locked(
            lambda s: core.logout_all(s, include_history=include_history))
        self.say(f"Logged out all: deleted {count} account(s)"
                 + (" and claim history." if include_history else
                    "; claim history kept."))

    # -- watch -------------------------------------------------------------
    def set_watch(self, enabled):
        if enabled and not self.watch_enabled:
            self.watch_enabled = True
            self._watch_stop.clear()
            self._watch_thread = threading.Thread(target=self._watch_loop, daemon=True)
            self._watch_thread.start()
            self.say("Watch on: checking every 30 minutes until claimed today.")
        elif not enabled and self.watch_enabled:
            self.watch_enabled = False
            self._watch_stop.set()
            self.say("Watch off.")

    def _watch_loop(self):
        while not self._watch_stop.is_set():
            try:
                done = self.run_locked(lambda store: core.watch_cycle(
                    store, dry_run=self.dry_run, force=self.force,
                    notify_result=True,
                    on_result=lambda r: self.messages.append(r["message"])))
            except core.ClaimError as exc:
                self.messages.append(f"Watch: {exc}")
                done = False
            if done:
                self.messages.append("Watch: all accounts claimed today; stopping.")
                self.watch_enabled = False
                return
            self._watch_stop.wait(core.WATCH_INTERVAL_SECONDS)

    def status_lines(self):
        store = self.load_store()
        lines = [f"Ncell Daily Free 100MB Claim  ({core.nepal_today()} Nepal)"
                 + ("  [DRY RUN]" if self.dry_run else "")
                 + ("  [watch on]" if self.watch_enabled else "")]
        if not store.accounts:
            lines.append("No account yet. Press l to log in with OTP.")
        for account in store.accounts:
            marker = "*" if account.msisdn == store.active_msisdn else " "
            lines.append(
                f"{marker} {account.display_name}"
                f"  {'logged in' if account.logged_in else 'not logged in'}"
                f"  {'claimed today' if account.claimed_today() else 'not claimed today'}")
        return lines


MENU = ("[c]heck  [Enter/k] claim  [A] claim all  [l]ogin/add  [s]witch  "
        "[w]atch  [h]istory  [o] logout  [d]elete  [X] logout all  [q]uit")


def run_line_ui(tui):
    print(core.ONE_SESSION_WARNING)
    while True:
        print()
        for line in tui.status_lines():
            print(line)
        print(MENU)
        try:
            choice = input("> ").strip()
        except EOFError:
            return 0
        try:
            if choice in ("q", "quit", "exit"):
                tui.set_watch(False)
                return 0
            elif choice == "c":
                tui.check_or_claim(dry=True)
            elif choice in ("", "k"):
                tui.check_or_claim(dry=False)
            elif choice == "A":
                tui.claim_all()
            elif choice == "l":
                tui.login(input, getpass.getpass)
            elif choice == "s":
                tui.switch(input)
            elif choice == "w":
                tui.set_watch(not tui.watch_enabled)
            elif choice == "h":
                tui.history()
            elif choice == "o":
                tui.logout()
            elif choice == "d":
                if input("Delete active account and its tokens? [y/N] ").strip().lower() == "y":
                    tui.logout(delete=True)
            elif choice == "X":
                tui.logout_all(input)
            else:
                print("Unknown key. " + MENU)
        except core.ClaimError as exc:
            print(str(exc))


def run_curses_ui(tui):
    import curses

    def main_loop(stdscr):
        curses.curs_set(0)
        stdscr.timeout(1000)

        def ask(prompt):
            curses.echo()
            curses.curs_set(1)
            height, _ = stdscr.getmaxyx()
            stdscr.addstr(height - 2, 0, prompt)
            stdscr.clrtoeol()
            value = stdscr.getstr(height - 2, len(prompt), 40).decode("utf-8", "replace")
            curses.noecho()
            curses.curs_set(0)
            return value

        def ask_secret(prompt):
            curses.noecho()  # OTP must not echo to the screen
            curses.curs_set(1)
            height, _ = stdscr.getmaxyx()
            stdscr.addstr(height - 2, 0, prompt)
            stdscr.clrtoeol()
            value = stdscr.getstr(height - 2, len(prompt), 16).decode("utf-8", "replace")
            curses.curs_set(0)
            return value

        while True:
            stdscr.erase()
            row = 0
            for line in tui.status_lines():
                stdscr.addstr(row, 0, line[:120])
                row += 1
            stdscr.addstr(row + 1, 0, core.ONE_SESSION_WARNING[:120])
            stdscr.addstr(row + 3, 0, MENU[:120])
            height, _ = stdscr.getmaxyx()
            for i, message in enumerate(tui.messages[-10:]):
                if row + 5 + i < height:
                    stdscr.addstr(row + 5 + i, 0, message[:120])
            stdscr.refresh()
            key = stdscr.getch()
            if key == -1:
                continue
            ch = chr(key) if 0 <= key < 256 else ""
            try:
                if ch == "q":
                    tui.set_watch(False)
                    return
                elif ch == "c":
                    tui.check_or_claim(dry=True)
                elif ch in ("\n", "\r", "k"):
                    tui.check_or_claim(dry=False)
                elif ch == "A":
                    tui.claim_all()
                elif ch == "l":
                    tui.login(ask, ask_secret)
                elif ch == "s":
                    tui.switch(ask)
                elif ch == "w":
                    tui.set_watch(not tui.watch_enabled)
                elif ch == "h":
                    tui.history()
                elif ch == "o":
                    tui.logout()
                elif ch == "d":
                    if ask("Delete active account and its tokens? [y/N] ").strip().lower() == "y":
                        tui.logout(delete=True)
                elif ch == "X":
                    tui.logout_all(ask)
            except core.ClaimError as exc:
                tui.messages.append(str(exc))

    curses.wrapper(main_loop)
    return 0


def run_headless(tui, watch=False):
    """Cron/--watch mode: claim all accounts; exit code per docstring."""
    stop = threading.Event()
    while True:
        try:
            def cycle(store):
                if not store.accounts:
                    raise core.LoginNeeded(
                        "No saved login. Run once interactively to do the OTP login.")
                return core.watch_cycle(
                    store, dry_run=tui.dry_run, force=tui.force,
                    notify_result=True,
                    on_result=lambda r: print(r["message"], flush=True))
            done = tui.run_locked(cycle)
        except core.ClaimError as exc:
            print(str(exc), file=sys.stderr)
            return exc.exit_code
        if not watch or done:
            return 0
        print("Watch: not claimed yet; next check in 30 minutes.", flush=True)
        try:
            stop.wait(core.WATCH_INTERVAL_SECONDS)
        except KeyboardInterrupt:
            return 130


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Ncell daily free 100MB claim TUI (claim-only).")
    parser.add_argument("--dry-run", action="store_true",
                        help="check only; claiming disabled")
    parser.add_argument("--login", action="store_true",
                        help="do a fresh OTP login first, then open the UI")
    parser.add_argument("--force", action="store_true",
                        help="ignore the local already-claimed-today record")
    parser.add_argument("--watch", action="store_true",
                        help="headless watch: claim all every 30 min until claimed today")
    parser.add_argument("--self-test", action="store_true",
                        help="run offline matcher/fixture checks and exit")
    parser.add_argument("--state", type=Path, default=None,
                        help="state file path (default: platform state dir)")
    args = parser.parse_args(argv)

    if args.self_test:
        return core.self_test()

    state_path = (args.state or core.default_state_path()).expanduser()
    tui = Tui(state_path, dry_run=args.dry_run, force=args.force)
    try:
        if args.watch:
            return run_headless(tui, watch=True)
        if not sys.stdin.isatty():
            if args.login:
                raise core.LoginNeeded("--login needs an interactive terminal.")
            return run_headless(tui)
        if args.login:
            tui.login(input, getpass.getpass)
        try:
            import curses  # noqa: F401  (absent on Windows)
        except ImportError:
            return run_line_ui(tui)
        return run_curses_ui(tui)
    except core.ClaimError as exc:
        print(str(exc), file=sys.stderr)
        return exc.exit_code
    except KeyboardInterrupt:
        print("\nInterrupted.", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
