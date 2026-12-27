#!/usr/bin/env python3
"""Native Tkinter GUI for the Ncell daily free 100MB claim tool.

One small window, claim-only, stdlib only. Close the window and choose:
Quit completely, or keep running in the background (watch/auto-claim
continues; Tkinter has no system-tray API, so relaunching the binary
reopens the running instance and `--quit` stops it).

WARNING: Ncell allows one session per number; OTP login here logs your
phone app out. Unofficial; not affiliated with Ncell.
"""

import argparse
import json
import queue
import sys
import threading
from pathlib import Path

# Works as a script (python/gui/ -> python/) and PyInstaller-frozen
# (claim_core bundled beside the entry point).
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import claim_core as core  # noqa: E402

I18N = {
    "en": {
        "title": "Ncell Free 100MB Claim", "claim": "Claim 100MB",
        "check": "Check", "claim_all": "Claim all", "watch": "Auto-claim watch (30 min)",
        "send_otp": "Send OTP", "verify": "Verify OTP", "number": "Ncell number",
        "label": "Label (optional)", "otp": "OTP code", "account": "Account",
        "history": "History", "logout": "Logout", "quit": "Quit",
        "logout_active": "Logout (delete tokens)", "remove": "Remove account",
        "logout_all": "Logout all / delete all data", "add": "Add account",
        "claimed": "Claimed today", "not_claimed": "Not claimed today",
        "logged_out": "Not logged in", "working": "Working…",
        "close_title": "Close Ncell Claim?",
        "close_body": "Quit completely, or keep running in the background?\n"
                      "Background keeps watch/auto-claim running. Relaunch "
                      "the app to reopen the window.",
        "keep_bg": "Keep running in background", "cancel": "Cancel",
        "remember": "Remember my choice",
    },
    "ne": {
        "title": "Ncell निःशुल्क 100MB दाबी", "claim": "100MB दाबी गर्नुहोस्",
        "check": "जाँच", "claim_all": "सबै दाबी", "watch": "Auto-claim watch (३० मिनेट)",
        "send_otp": "OTP पठाउनुहोस्", "verify": "OTP प्रमाणित", "number": "Ncell नम्बर",
        "label": "लेबल (वैकल्पिक)", "otp": "OTP कोड", "account": "खाता",
        "history": "इतिहास", "logout": "लगआउट", "quit": "बन्द गर्नुहोस्",
        "logout_active": "लगआउट (टोकन मेट्नुहोस्)", "remove": "खाता हटाउनुहोस्",
        "logout_all": "सबै लगआउट / सबै डाटा मेट्नुहोस्", "add": "खाता थप्नुहोस्",
        "claimed": "आज दाबी भयो", "not_claimed": "आज दाबी भएको छैन",
        "logged_out": "लगइन छैन", "working": "काम हुँदैछ…",
        "close_title": "Ncell Claim बन्द गर्ने?",
        "close_body": "पूर्ण रूपमा बन्द गर्ने, वा पृष्ठभूमिमा चलाइराख्ने?\n"
                      "पृष्ठभूमिमा watch/auto-claim चलिरहन्छ।",
        "keep_bg": "पृष्ठभूमिमा चलाइराख्नुहोस्", "cancel": "रद्द",
        "remember": "मेरो रोजाइ सम्झनुहोस्",
    },
}


def settings_path(state_path):
    return state_path.parent / "gui-settings.json"


def command_path(state_path):
    return state_path.parent / "gui-command.txt"


def load_settings(state_path):
    try:
        data = json.loads(settings_path(state_path).read_text(encoding="utf-8"))
        if isinstance(data, dict):
            return data
    except (OSError, ValueError):
        pass
    return {}


def save_settings(state_path, settings):
    try:
        settings_path(state_path).parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        settings_path(state_path).write_text(
            json.dumps(settings, ensure_ascii=False), encoding="utf-8")
    except OSError:
        pass


def send_command(state_path, command):
    try:
        command_path(state_path).parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        command_path(state_path).write_text(command, encoding="utf-8")
        return True
    except OSError:
        return False


class GuiApp:
    def __init__(self, root, state_path, dry_run=False, force=False,
                 force_login=False, start_watch=False):
        import tkinter as tk
        from tkinter import ttk
        self.tk, self.ttk = tk, ttk
        self.root = root
        self.state_path = state_path
        self.dry_run = dry_run
        self.force = force
        self.needs_login = force_login
        self.settings = load_settings(state_path)
        self.lang = self.settings.get("lang", "en")
        self.busy = False
        self.pending_msisdn = ""
        self.show_login = force_login
        self.watch_enabled = False
        self._watch_stop = threading.Event()
        self.results = queue.Queue()
        self.op_lock = threading.Lock()

        root.title(self.t("title"))
        root.geometry("400x580")
        root.minsize(340, 480)
        root.protocol("WM_DELETE_WINDOW", self.on_close)

        pad = {"padx": 20, "pady": 4}
        self.frame = ttk.Frame(root, padding=8)
        self.frame.pack(fill="both", expand=True)
        header = ttk.Frame(self.frame)
        header.pack(fill="x", **pad)
        self.title_label = ttk.Label(header, text=self.t("title"),
                                     font=("TkDefaultFont", 14, "bold"))
        self.title_label.pack(side="left")
        self.lang_button = ttk.Button(
            header, text="नेपाली" if self.lang == "en" else "English",
            command=self.toggle_lang, width=8)
        self.lang_button.pack(side="right")

        self.status_label = ttk.Label(self.frame, text="", wraplength=340)
        self.status_label.pack(fill="x", **pad)
        self.warning_label = ttk.Label(
            self.frame, text=core.ONE_SESSION_WARNING, wraplength=340,
            foreground="#8a6d00")
        self.warning_label.pack(fill="x", **pad)

        # Login section (logged-out / add-account state)
        self.login_frame = ttk.Frame(self.frame)
        self.number_var, self.label_var, self.otp_var = (
            tk.StringVar(), tk.StringVar(), tk.StringVar())
        self.number_entry = ttk.Entry(self.login_frame, textvariable=self.number_var)
        self.label_entry = ttk.Entry(self.login_frame, textvariable=self.label_var)
        self.otp_entry = ttk.Entry(self.login_frame, textvariable=self.otp_var, show="•")
        self.send_button = ttk.Button(self.login_frame, command=self.send_otp)
        self.verify_button = ttk.Button(self.login_frame, command=self.verify_otp)
        self.number_label = ttk.Label(self.login_frame)
        self.label_label = ttk.Label(self.login_frame)
        self.otp_label = ttk.Label(self.login_frame)
        for widget in (self.number_label, self.number_entry,
                       self.label_label, self.label_entry, self.send_button,
                       self.otp_label, self.otp_entry, self.verify_button):
            widget.pack(fill="x", pady=2)

        # Main section (logged-in state)
        self.main_frame = ttk.Frame(self.frame)
        self.account_var = tk.StringVar()
        self.account_box = ttk.Combobox(self.main_frame, textvariable=self.account_var,
                                        state="readonly")
        self.account_box.bind("<<ComboboxSelected>>", lambda _e: self.switch_account())
        self.account_box.pack(fill="x", pady=3)
        self.claim_button = ttk.Button(self.main_frame, command=lambda: self.claim(False))
        self.claim_button.pack(fill="x", pady=6, ipady=8)
        row = ttk.Frame(self.main_frame)
        row.pack(fill="x")
        self.check_button = ttk.Button(row, command=lambda: self.claim(True))
        self.check_button.pack(side="left", expand=True, fill="x", padx=(0, 3))
        self.claim_all_button = ttk.Button(row, command=self.claim_all)
        self.claim_all_button.pack(side="left", expand=True, fill="x", padx=(3, 0))
        self.watch_var = tk.BooleanVar()
        self.watch_check = ttk.Checkbutton(
            self.main_frame, variable=self.watch_var, command=self.toggle_watch)
        self.watch_check.pack(anchor="w", pady=6)

        self.message_label = ttk.Label(self.frame, text="", wraplength=340)
        self.message_label.pack(fill="x", **pad)

        self.history_text = tk.Text(self.frame, height=8, wrap="word",
                                    font=("TkDefaultFont", 9))
        self.history_visible = False

        footer = ttk.Frame(self.frame)
        footer.pack(side="bottom", fill="x", **pad)
        self.history_button = ttk.Button(footer, command=self.toggle_history)
        self.history_button.pack(side="left")
        self.add_button = ttk.Button(footer, command=self.toggle_login)
        self.add_button.pack(side="left", padx=3)
        self.logout_button = ttk.Menubutton(footer)
        menu = tk.Menu(self.logout_button, tearoff=0)
        self.logout_menu = menu
        self.logout_button["menu"] = menu
        self.logout_button.pack(side="left", padx=3)
        self.quit_button = ttk.Button(footer, command=self.quit)
        self.quit_button.pack(side="right")

        self.apply_lang()
        self.refresh()
        if start_watch:
            self.watch_var.set(True)
            self.toggle_watch()
        self.root.after(150, self.poll_results)
        self.root.after(700, self.poll_command)

    # -- helpers ---------------------------------------------------------
    def t(self, key):
        return I18N[self.lang].get(key, I18N["en"].get(key, key))

    def load_store(self):
        return core.AccountStore.load(self.state_path)

    def run_locked(self, fn):
        with self.op_lock:
            with core.FileLock(self.state_path):
                return fn(self.load_store())

    def set_busy(self, busy):
        self.busy = busy
        state = "disabled" if busy else "normal"
        for widget in (self.send_button, self.verify_button, self.claim_button,
                       self.check_button, self.claim_all_button, self.add_button):
            widget.configure(state=state)
        if busy:
            self.message_label.configure(text=self.t("working"))

    def run_async(self, fn, on_done=None):
        if self.busy:
            return
        self.set_busy(True)

        def work():
            try:
                self.results.put(("ok", self.run_locked(fn), on_done))
            except Exception as exc:  # ClaimError and unexpected
                self.results.put(("error", str(exc), on_done))

        threading.Thread(target=work, daemon=True).start()

    def poll_results(self):
        try:
            while True:
                kind, payload, on_done = self.results.get_nowait()
                self.set_busy(False)
                if kind == "error":
                    self.message_label.configure(text=payload)
                elif on_done:
                    on_done(payload)
                self.refresh()
        except queue.Empty:
            pass
        self.root.after(150, self.poll_results)

    def poll_command(self):
        path = command_path(self.state_path)
        try:
            command = path.read_text(encoding="utf-8").strip()
            path.unlink()
        except OSError:
            command = ""
        if command == "open":
            self.root.deiconify()
            self.root.lift()
            self.refresh()
        elif command == "quit":
            self.quit()
            return
        elif command == "claim":
            self.claim(False)
        elif command == "watch":
            self.watch_var.set(not self.watch_enabled)
            self.toggle_watch()
        self.root.after(700, self.poll_command)

    # -- UI state ----------------------------------------------------------
    def apply_lang(self):
        self.root.title(self.t("title"))
        self.title_label.configure(text=self.t("title"))
        self.lang_button.configure(text="नेपाली" if self.lang == "en" else "English")
        self.number_label.configure(text=self.t("number"))
        self.label_label.configure(text=self.t("label"))
        self.otp_label.configure(text=self.t("otp"))
        self.send_button.configure(text=self.t("send_otp"))
        self.verify_button.configure(text=self.t("verify"))
        self.claim_button.configure(text=self.t("claim"))
        self.check_button.configure(text=self.t("check"))
        self.claim_all_button.configure(text=self.t("claim_all"))
        self.watch_check.configure(text=self.t("watch"))
        self.history_button.configure(text=self.t("history"))
        self.add_button.configure(text=self.t("add"))
        self.logout_button.configure(text=self.t("logout"))
        self.quit_button.configure(text=self.t("quit"))
        menu = self.logout_menu
        menu.delete(0, "end")
        menu.add_command(label=self.t("logout_active"), command=self.logout_active)
        menu.add_command(label=self.t("remove"), command=self.remove_account)
        menu.add_separator()
        menu.add_command(label=self.t("logout_all"), command=self.logout_all)
        self.refresh()

    def toggle_lang(self):
        self.lang = "ne" if self.lang == "en" else "en"
        self.settings["lang"] = self.lang
        save_settings(self.state_path, self.settings)
        self.apply_lang()

    def refresh(self):
        try:
            store = self.load_store()
        except core.ClaimError as exc:
            self.message_label.configure(text=str(exc))
            return
        active = store.active()
        logged_in = bool(active and active.logged_in) and not self.needs_login
        show_login = self.show_login or not logged_in
        self.login_frame.pack_forget()
        self.main_frame.pack_forget()
        if show_login:
            self.login_frame.pack(fill="x", padx=20, pady=4,
                                  before=self.message_label)
            self.warning_label.pack(fill="x", padx=20, pady=4,
                                    before=self.login_frame)
        else:
            self.warning_label.pack_forget()
            self.main_frame.pack(fill="x", padx=20, pady=4,
                                 before=self.message_label)
        if active:
            status = (f"{active.display_name} · "
                      f"{self.t('claimed') if active.claimed_today() else self.t('not_claimed')}"
                      f" · {core.nepal_today()}")
        else:
            status = f"{self.t('logged_out')} · {core.nepal_today()}"
        if self.dry_run:
            status += " · DRY RUN"
        self.status_label.configure(text=status)
        values = [f"{a.display_name}" for a in store.accounts]
        self.account_box.configure(values=values)
        if active:
            self.account_var.set(active.display_name)
        self._accounts = store.accounts
        if self.history_visible:
            entries = core.read_history(self.state_path, limit=50)
            self.history_text.delete("1.0", "end")
            self.history_text.insert("1.0", "\n".join(
                f"{e.get('time','')}  {e.get('number','')}  {e.get('result','')}"
                for e in entries) or "—")

    def toggle_login(self):
        self.show_login = not self.show_login
        self.refresh()

    def toggle_history(self):
        self.history_visible = not self.history_visible
        if self.history_visible:
            self.history_text.pack(fill="both", expand=True, padx=20, pady=4,
                                   before=self.message_label)
        else:
            self.history_text.pack_forget()
        self.refresh()

    # -- actions -----------------------------------------------------------
    def send_otp(self):
        raw = self.number_var.get().strip()
        label = self.label_var.get().strip()[:40]
        try:
            msisdn = core.normalize_msisdn(raw)
        except core.ClaimError as exc:
            self.message_label.configure(text=str(exc))
            return

        def fn(store):
            account = store.ensure(msisdn, label)
            core.request_otp(account, msisdn)
            store.save()
            return msisdn

        def done(msisdn):
            self.pending_msisdn = msisdn
            self.message_label.configure(
                text=f"OTP sent to {core.mask_msisdn(msisdn)}. "
                     + core.ONE_SESSION_WARNING)
            self.otp_entry.focus_set()

        self.run_async(fn, done)

    def verify_otp(self):
        otp = self.otp_var.get().strip()
        pending = self.pending_msisdn

        def fn(store):
            account = store.get(pending) or store.active()
            if account is None:
                raise core.LoginNeeded("Request an OTP first.")
            core.validate_otp(account, otp)
            store.active_msisdn = account.msisdn
            store.save()
            return account.display_name

        def done(name):
            self.needs_login = False
            self.show_login = False
            self.otp_var.set("")
            self.message_label.configure(text=f"Logged in as {name}.")

        self.run_async(fn, done)

    def switch_account(self):
        index = self.account_box.current()
        if index < 0 or index >= len(getattr(self, "_accounts", [])):
            return
        msisdn = self._accounts[index].msisdn
        self.run_async(lambda store: store.set_active(msisdn).display_name,
                       lambda name: self.message_label.configure(
                           text=f"Active account: {name}"))

    def claim(self, dry):
        if self.needs_login:
            self.message_label.configure(text="Fresh OTP login required (--login).")
            self.show_login = True
            self.refresh()
            return
        dry = dry or self.dry_run

        def fn(store):
            account = store.active()
            if account is None:
                raise core.LoginNeeded("No account yet. Log in with OTP first.")
            return core.check_and_claim(account, dry_run=dry, force=self.force,
                                        notify_result=not dry)

        self.run_async(fn, lambda r: self.message_label.configure(text=r["message"]))

    def claim_all(self):
        if self.dry_run:
            self.message_label.configure(text="Dry-run mode: claiming is disabled.")
            return

        def fn(store):
            if not store.accounts:
                raise core.LoginNeeded("No accounts yet. Log in with OTP first.")
            return core.claim_all(store, force=self.force, notify_result=True)

        self.run_async(fn, lambda rs: self.message_label.configure(
            text="\n".join(r["message"] for r in rs)))

    # -- watch ---------------------------------------------------------------
    def toggle_watch(self):
        enabled = bool(self.watch_var.get())
        if enabled and not self.watch_enabled:
            self.watch_enabled = True
            self._watch_stop.clear()
            threading.Thread(target=self._watch_loop, daemon=True).start()
            self.message_label.configure(
                text="Watch on: checking every 30 minutes until claimed today.")
        elif not enabled and self.watch_enabled:
            self.watch_enabled = False
            self._watch_stop.set()
            self.message_label.configure(text="Watch off.")

    def _watch_loop(self):
        while not self._watch_stop.is_set():
            try:
                done = self.run_locked(lambda store: core.watch_cycle(
                    store, dry_run=self.dry_run, force=self.force,
                    notify_result=True,
                    on_result=lambda r: self.results.put(
                        ("ok", r["message"], lambda m: self.message_label.configure(text=m)))))
            except core.ClaimError as exc:
                self.results.put(("error", f"Watch: {exc}", None))
                done = False
            if done:
                self.watch_enabled = False
                self.results.put(("ok", None, lambda _x: (
                    self.watch_var.set(False),
                    self.message_label.configure(
                        text="Watch: all accounts claimed today; stopping."))))
                return
            self._watch_stop.wait(core.WATCH_INTERVAL_SECONDS)

    # -- logout ----------------------------------------------------------------
    def _confirm(self, title, body):
        from tkinter import messagebox
        return messagebox.askyesno(title, body, parent=self.root)

    def logout_active(self):
        def fn(store):
            account = store.active()
            if account is None:
                raise core.ClaimError("No account selected.")
            core.logout(account)
            return account.display_name

        self.run_async(fn, lambda name: self.message_label.configure(
            text=f"Tokens deleted for {name}."))

    def remove_account(self):
        store = self.load_store()
        active = store.active()
        if active is None:
            return
        if not self._confirm(self.t("remove"),
                             f"Remove {active.display_name} and its tokens?"):
            return

        def fn(store):
            account = store.active()
            name = account.display_name
            core.delete_state(account)
            return name

        self.run_async(fn, lambda name: self.message_label.configure(
            text=f"Removed {name}."))

    def logout_all(self):
        store = self.load_store()
        if not store.accounts:
            self.message_label.configure(text="No saved accounts or data.")
            return
        if not self._confirm(
                self.t("logout_all"),
                f"Logout ALL {len(store.accounts)} account(s) and delete all "
                "saved tokens/state? This cannot be undone."):
            return
        include_history = self._confirm(
            self.t("history"), "Also delete claim history?")
        self.watch_var.set(False)
        self.toggle_watch()

        def fn(store):
            return core.logout_all(store, include_history=include_history)

        def done(count):
            self.show_login = True
            self.message_label.configure(
                text=f"Logged out all: deleted {count} account(s)"
                     + (" and claim history." if include_history
                        else "; claim history kept."))

        self.run_async(fn, done)

    # -- close / background / quit ---------------------------------------------
    def on_close(self):
        choice = self.settings.get("closeAction", "ask")
        if choice == "quit":
            self.quit()
        elif choice == "background":
            self.go_background()
        else:
            self.ask_close()

    def ask_close(self):
        tk, ttk = self.tk, self.ttk
        dialog = tk.Toplevel(self.root)
        dialog.title(self.t("close_title"))
        dialog.transient(self.root)
        dialog.grab_set()
        dialog.resizable(False, False)
        ttk.Label(dialog, text=self.t("close_body"), wraplength=320).pack(
            padx=16, pady=12)
        remember = tk.BooleanVar()
        ttk.Checkbutton(dialog, text=self.t("remember"),
                        variable=remember).pack(anchor="w", padx=16)

        def choose(action):
            if remember.get() and action in ("quit", "background"):
                self.settings["closeAction"] = action
                save_settings(self.state_path, self.settings)
            dialog.destroy()
            if action == "quit":
                self.quit()
            elif action == "background":
                self.go_background()

        row = ttk.Frame(dialog)
        row.pack(padx=16, pady=12)
        ttk.Button(row, text=self.t("quit"),
                   command=lambda: choose("quit")).pack(side="left", padx=3)
        ttk.Button(row, text=self.t("keep_bg"),
                   command=lambda: choose("background")).pack(side="left", padx=3)
        ttk.Button(row, text=self.t("cancel"),
                   command=lambda: choose("cancel")).pack(side="left", padx=3)
        dialog.protocol("WM_DELETE_WINDOW", lambda: choose("cancel"))

    def go_background(self):
        # Tkinter has no tray API: hide the window, keep watch running.
        # Relaunching the app reopens this instance; --quit stops it.
        self.root.withdraw()
        core.notify("Ncell claim running in background",
                    "Watch/auto-claim continues. Relaunch the app to reopen.")

    def quit(self):
        self.watch_enabled = False
        self._watch_stop.set()
        self.root.destroy()


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Ncell daily free 100MB claim GUI (native window, claim-only).")
    parser.add_argument("--dry-run", action="store_true",
                        help="check only; claiming disabled")
    parser.add_argument("--login", action="store_true",
                        help="require a fresh OTP login before check/claim")
    parser.add_argument("--force", action="store_true",
                        help="ignore the local already-claimed-today record")
    parser.add_argument("--watch", action="store_true",
                        help="start with watch/auto-claim on (every 30 min)")
    parser.add_argument("--quit", action="store_true",
                        help="stop a background-running GUI instance")
    parser.add_argument("--claim-now", action="store_true",
                        help="tell a running GUI instance to claim now")
    parser.add_argument("--self-test", action="store_true",
                        help="run offline matcher/fixture checks and exit")
    parser.add_argument("--state", type=Path, default=None,
                        help="state file path (default: platform state dir)")
    args = parser.parse_args(argv)

    if args.self_test:
        return core.self_test()

    state_path = (args.state or core.default_state_path()).expanduser()
    lock_path = state_path.parent / "gui.lock"
    instance_lock = core.FileLock(state_path, lock_path=lock_path)
    try:
        instance_lock.acquire()
    except core.AlreadyRunning:
        command = "quit" if args.quit else "claim" if args.claim_now else "open"
        send_command(state_path, command)
        print(f"GUI already running; sent '{command}'.")
        return 0
    if args.quit or args.claim_now:
        instance_lock.release()
        print("No GUI instance is running.")
        return 0

    try:
        import tkinter as tk
    except ImportError:
        instance_lock.release()
        print("Tkinter is not installed. On Linux install python3-tk, "
              "or use the TUI version.", file=sys.stderr)
        return 1
    root = tk.Tk()
    GuiApp(root, state_path, dry_run=args.dry_run, force=args.force,
           force_login=args.login, start_watch=args.watch)
    try:
        root.mainloop()
    finally:
        instance_lock.release()
    return 0


if __name__ == "__main__":
    sys.exit(main())
