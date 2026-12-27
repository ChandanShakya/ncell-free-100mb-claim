//! Native-window GUI for the claim-only Ncell daily free 100MB tool.
//!
//! A real desktop window (egui/eframe, glow/OpenGL backend): no
//! browser, no local HTTP server, no bound port. One column, one
//! primary Claim button; accounts/history/logout/settings live in a
//! small footer. Light/dark follows the OS. English/नेपाली toggle.
//!
//! Closing the window asks: Quit / Keep running in background /
//! Cancel, with "remember my choice" persisted in `settings.json`
//! next to the state file. Background keeps watch/auto-claim running
//! with the window hidden to the system tray (menu: Open / Claim now
//! / Watch on-off / Quit). If no tray is available the process still
//! keeps running: relaunching the binary reopens the window, and
//! `--quit` stops it. Relaunch/--quit talk to the running instance
//! through a `gui-command.json` file next to the state file (the
//! file lock decides who is the running instance) — no socket, no
//! port.
//!
//! All network work runs on a worker thread that owns the store;
//! the UI thread only renders snapshots it receives over a channel.
//!
//! Flags: --dry-run --login --force --watch --self-test --state PATH
//!        --quit (stop a background instance)

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use ncell_claim_core::client::{
    all_claimed_today, check_account, claim_account, claim_all, logout, send_otp, validate_otp,
    AccountOutcome, OutcomeKind, PendingLogin,
};
use ncell_claim_core::state::{default_state_path, write_private_atomic, FileLock, Store};
use ncell_claim_core::{
    mask_msisdn, notify, watch_interval_secs, ClaimError, ONE_SESSION_WARNING,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Args
// ---------------------------------------------------------------------------

struct Args {
    dry_run: bool,
    login: bool,
    force: bool,
    watch: bool,
    self_test: bool,
    quit: bool,
    state: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        dry_run: false,
        login: false,
        force: false,
        watch: false,
        self_test: false,
        quit: false,
        state: None,
    };
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--dry-run" => args.dry_run = true,
            "--login" => args.login = true,
            "--force" => args.force = true,
            "--watch" => args.watch = true,
            "--self-test" => args.self_test = true,
            "--quit" => args.quit = true,
            "--state" => {
                let value = iter.next().ok_or("--state needs a path")?;
                args.state = Some(PathBuf::from(value));
            }
            "--help" | "-h" => {
                println!(
                    "ncell-claim-gui -- claim Ncell's daily free Rs. 0 / 100MB pack (native window)\n\
                     \n\
                     Flags:\n\
                     \x20 --dry-run     check only, never subscribe (Claim disabled)\n\
                     \x20 --login       require a fresh OTP login before check/claim\n\
                     \x20 --force       ignore the local already-claimed-today record\n\
                     \x20 --watch       start with watch/auto-claim on (every 30 min until claimed)\n\
                     \x20 --state PATH  state file (default: platform state dir, or $NCELL_CLAIM_STATE)\n\
                     \x20 --quit        stop a running (background) instance and exit\n\
                     \x20 --self-test   offline matcher checks, exit nonzero on failure\n\
                     \n\
                     Closing the window asks whether to quit or keep running in the\n\
                     background (system tray). Relaunching reopens a background instance.\n\
                     \n\
                     {ONE_SESSION_WARNING}"
                );
                std::process::exit(0);
            }
            other => return Err(format!("Unknown flag: {other} (try --help)")),
        }
    }
    Ok(args)
}

// ---------------------------------------------------------------------------
// Settings (settings.json next to the state file) + instance commands
// (gui-command.json, same folder). Neither holds tokens.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum CloseAction {
    Ask,
    Quit,
    Background,
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    En,
    Ne,
}

#[derive(Clone, Copy)]
struct Settings {
    close_action: CloseAction,
    lang: Lang,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { close_action: CloseAction::Ask, lang: Lang::En }
    }
}

fn sibling(state_path: &Path, name: &str) -> PathBuf {
    state_path
        .parent()
        .map(|p| p.join(name))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn load_settings(state_path: &Path) -> Settings {
    let mut settings = Settings::default();
    if let Ok(text) = std::fs::read_to_string(sibling(state_path, "settings.json")) {
        if let Ok(data) = serde_json::from_str::<Value>(&text) {
            settings.close_action = match data.get("closeAction").and_then(|v| v.as_str()) {
                Some("quit") => CloseAction::Quit,
                Some("background") => CloseAction::Background,
                _ => CloseAction::Ask,
            };
            if data.get("language").and_then(|v| v.as_str()) == Some("ne") {
                settings.lang = Lang::Ne;
            }
        }
    }
    settings
}

fn save_settings(state_path: &Path, settings: &Settings) {
    let payload = json!({
        "closeAction": match settings.close_action {
            CloseAction::Ask => "ask",
            CloseAction::Quit => "quit",
            CloseAction::Background => "background",
        },
        "language": match settings.lang { Lang::En => "en", Lang::Ne => "ne" },
    });
    let _ = write_private_atomic(
        &sibling(state_path, "settings.json"),
        &format!("{payload}\n"),
    );
}

/// Ask the running instance to do something ("show", "quit", "claim").
fn write_command(state_path: &Path, action: &str) -> Result<(), ClaimError> {
    let payload = json!({
        "action": action,
        "nonce": ncell_claim_core::random_hex(8),
        "atMs": ncell_claim_core::now_unix_ms(),
    });
    write_private_atomic(
        &sibling(state_path, "gui-command.json"),
        &format!("{payload}\n"),
    )
}

/// `--quit`: if an instance holds the lock, ask it to quit and wait
/// for the lock to free. Exit code for the process.
fn quit_running_instance(state_path: &Path) -> i32 {
    match FileLock::acquire(state_path) {
        Ok(_lock) => {
            println!("No running instance to quit.");
            0
        }
        Err(_) => {
            if let Err(e) = write_command(state_path, "quit") {
                eprintln!("{e}");
                return 1;
            }
            // The instance polls the command file; give it time to
            // finish any in-flight claim and exit.
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(200));
                if FileLock::acquire(state_path).is_ok() {
                    println!("Background instance stopped.");
                    return 0;
                }
            }
            eprintln!(
                "Instance did not stop within 20s. If the TUI is running instead, \
                 close it there (Ctrl-C / menu 0)."
            );
            1
        }
    }
}

// ---------------------------------------------------------------------------
// Worker thread: owns the store, does all network work, runs watch.
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct AccountInfo {
    label: String,
    msisdn: String,
    masked: String,
    logged_in: bool,
    claimed_today: bool,
    active: bool,
}

#[derive(Clone, Default)]
struct Snapshot {
    accounts: Vec<AccountInfo>,
    watch: bool,
    needs_login: bool,
    otp_sent_to: Option<String>,
    pack_available: Option<bool>,
    pack_title: String,
    results: Vec<String>,
    history: Vec<String>,
}

impl Snapshot {
    fn active(&self) -> Option<&AccountInfo> {
        self.accounts.iter().find(|a| a.active)
    }
}

enum Cmd {
    SendOtp { msisdn: String, label: String },
    ValidateOtp { otp: String },
    CancelLogin,
    Check,
    Claim,
    ClaimAll,
    Switch(String),
    Logout,
    RemoveAccount,
    LogoutAll { clear_history: bool },
    SetWatch(bool),
    Shutdown,
}

enum Event {
    Update { snapshot: Snapshot, message: Option<String> },
    ShowWindow,
    QuitApp,
}

struct Worker {
    store: Store,
    pending: Option<PendingLogin>,
    watch: bool,
    next_watch: Instant,
    needs_login: bool,
    pack_available: Option<bool>,
    pack_title: String,
    results: Vec<String>,
    dry_run: bool,
    force: bool,
    command_path: PathBuf,
    last_command_nonce: String,
}

impl Worker {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            accounts: self
                .store
                .accounts
                .iter()
                .map(|a| AccountInfo {
                    label: a.label.clone(),
                    msisdn: a.msisdn.clone(),
                    masked: mask_msisdn(&a.msisdn),
                    logged_in: a.logged_in(),
                    claimed_today: a.claimed_today(),
                    active: a.msisdn == self.store.active_msisdn,
                })
                .collect(),
            watch: self.watch,
            needs_login: self.needs_login,
            otp_sent_to: self.pending.as_ref().map(|p| mask_msisdn(&p.msisdn)),
            pack_available: self.pack_available,
            pack_title: self.pack_title.clone(),
            results: self.results.clone(),
            history: self.store.read_history(50),
        }
    }

    fn record_outcomes(&mut self, outcomes: &[AccountOutcome]) {
        // Per-number lines only for claim-all; a single outcome is
        // already the message, showing both would duplicate it.
        self.results = if outcomes.len() > 1 {
            outcomes.iter().map(|o| o.display_line()).collect()
        } else {
            Vec::new()
        };
        if let Some(first) = outcomes.first() {
            self.pack_available = Some(matches!(
                first.kind,
                OutcomeKind::Claimed | OutcomeKind::Available | OutcomeKind::AlreadyClaimed
            ));
            if !first.pack_title.is_empty() {
                self.pack_title = first.pack_title.clone();
            }
        }
    }

    fn active_idx(&self) -> Result<usize, ClaimError> {
        self.store
            .active_index()
            .ok_or_else(|| ClaimError::LoginNeeded("No account yet. Log in with OTP.".to_string()))
    }

    fn guard_login(&self) -> Result<(), ClaimError> {
        if self.needs_login {
            Err(ClaimError::LoginNeeded(
                "Fresh OTP login required (--login).".to_string(),
            ))
        } else {
            Ok(())
        }
    }

    /// Handle one command; returns the message to show, if any.
    fn handle(&mut self, cmd: Cmd) -> Option<String> {
        let result: Result<String, ClaimError> = (|| {
            match cmd {
                Cmd::SendOtp { msisdn, label } => {
                    let pending = send_otp(&self.store, &msisdn, &label)?;
                    let masked = mask_msisdn(&pending.msisdn);
                    self.pending = Some(pending);
                    Ok(format!("OTP sent to {masked}. Enter it below."))
                }
                Cmd::ValidateOtp { otp } => {
                    let pending = self
                        .pending
                        .clone()
                        .ok_or_else(|| ClaimError::msg("Send an OTP first."))?;
                    let idx = validate_otp(&mut self.store, &pending, &otp)?;
                    let masked = mask_msisdn(&self.store.accounts[idx].msisdn);
                    self.pending = None;
                    self.needs_login = false;
                    self.pack_available = None;
                    Ok(format!("Logged in as {masked}; tokens saved locally."))
                }
                Cmd::CancelLogin => {
                    self.pending = None;
                    Ok(String::new())
                }
                Cmd::Check => {
                    self.guard_login()?;
                    let idx = self.active_idx()?;
                    match check_account(&mut self.store, idx) {
                        Ok(Some((title, description))) => {
                            self.pack_available = Some(true);
                            self.pack_title = title;
                            Ok(format!("Pack available: {description}"))
                        }
                        Ok(None) => {
                            self.pack_available = Some(false);
                            Ok("Free 100MB pack is not in the catalog yet (it usually appears later in the day).".to_string())
                        }
                        Err(err) => Err(err),
                    }
                }
                Cmd::Claim => {
                    if self.dry_run {
                        return Err(ClaimError::msg("Dry run: claiming is disabled."));
                    }
                    self.guard_login()?;
                    let idx = self.active_idx()?;
                    let outcome = claim_account(&mut self.store, idx, self.force, false);
                    let message = outcome.message.clone();
                    self.record_outcomes(std::slice::from_ref(&outcome));
                    Ok(message)
                }
                Cmd::ClaimAll => {
                    self.guard_login()?;
                    if self.store.accounts.is_empty() {
                        return Err(ClaimError::LoginNeeded(
                            "No accounts yet. Log in with OTP.".to_string(),
                        ));
                    }
                    let outcomes = claim_all(&mut self.store, self.force, self.dry_run);
                    self.record_outcomes(&outcomes);
                    Ok(outcomes
                        .iter()
                        .map(|o| o.display_line())
                        .collect::<Vec<_>>()
                        .join("\n"))
                }
                Cmd::Switch(msisdn) => {
                    if self.store.index_of(&msisdn).is_none() {
                        return Err(ClaimError::msg("Unknown account."));
                    }
                    self.store.active_msisdn = msisdn.clone();
                    self.store.save()?;
                    self.pack_available = None;
                    self.results.clear();
                    Ok(format!("Active account: {}", mask_msisdn(&msisdn)))
                }
                Cmd::Logout => {
                    let idx = self.active_idx()?;
                    let masked = mask_msisdn(&self.store.accounts[idx].msisdn);
                    logout(&mut self.store, idx)?;
                    self.pack_available = None;
                    Ok(format!(
                        "Logged out {masked}: saved tokens deleted. The number stays saved; \
                         remove the account to forget it."
                    ))
                }
                Cmd::RemoveAccount => {
                    let idx = self.active_idx()?;
                    let removed = self.store.remove_account(idx)?;
                    self.pack_available = None;
                    self.results.clear();
                    Ok(format!(
                        "Removed account {}: number, label and tokens deleted.",
                        mask_msisdn(&removed.msisdn)
                    ))
                }
                Cmd::LogoutAll { clear_history } => {
                    let count = self.store.delete_all_saved_data(clear_history)?;
                    self.pending = None;
                    self.needs_login = false;
                    self.watch = false;
                    self.pack_available = None;
                    self.results.clear();
                    Ok(format!(
                        "Logged out everywhere: {count} account(s) and all saved tokens deleted{}.",
                        if clear_history { ", claim history deleted" } else { "" }
                    ))
                }
                Cmd::SetWatch(enabled) => {
                    self.watch = enabled;
                    if enabled {
                        // First cycle shortly after enabling.
                        self.next_watch = Instant::now() + Duration::from_secs(2);
                        Ok(format!(
                            "Watch on: checking every {} min until claimed today (only while this program runs).",
                            watch_interval_secs() / 60
                        ))
                    } else {
                        Ok("Watch off.".to_string())
                    }
                }
                Cmd::Shutdown => Ok(String::new()),
            }
        })();
        match result {
            Ok(message) if message.is_empty() => None,
            Ok(message) => Some(message),
            Err(err) => Some(err.to_string()),
        }
    }

    /// One watch cycle; returns a message when something changed.
    fn watch_cycle(&mut self) -> Option<String> {
        if self.store.accounts.iter().all(|a| !a.logged_in()) {
            return Some("Watch: waiting for a login.".to_string());
        }
        let outcomes = claim_all(&mut self.store, self.force, self.dry_run);
        self.record_outcomes(&outcomes);
        if !self.dry_run && all_claimed_today(&self.store) {
            self.watch = false;
            return Some("Watch: all accounts claimed today. Watch stopped.".to_string());
        }
        outcomes.first().map(|o| o.message.clone())
    }

    /// Poll gui-command.json (relaunch / --quit / tray-less control).
    /// Returns an event for the UI when the command needs the window.
    fn poll_command_file(&mut self) -> Option<Event> {
        let text = std::fs::read_to_string(&self.command_path).ok()?;
        let data: Value = serde_json::from_str(&text).ok()?;
        let nonce = data.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
        if nonce.is_empty() || nonce == self.last_command_nonce {
            return None;
        }
        self.last_command_nonce = nonce.to_string();
        let _ = std::fs::remove_file(&self.command_path);
        match data.get("action").and_then(|v| v.as_str()) {
            Some("show") => Some(Event::ShowWindow),
            Some("quit") => Some(Event::QuitApp),
            Some("claim") => {
                let message = self.handle(Cmd::Claim);
                Some(Event::Update { snapshot: self.snapshot(), message })
            }
            _ => None,
        }
    }
}

fn worker_loop(
    mut worker: Worker,
    cmd_rx: Receiver<Cmd>,
    event_tx: Sender<Event>,
    ctx: egui::Context,
) {
    let send = |event: Event| {
        let _ = event_tx.send(event);
        ctx.request_repaint();
    };
    send(Event::Update { snapshot: worker.snapshot(), message: None });
    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Cmd::Shutdown) => return,
            Ok(cmd) => {
                let message = worker.handle(cmd);
                send(Event::Update { snapshot: worker.snapshot(), message });
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(event) = worker.poll_command_file() {
                    send(event);
                }
                if worker.watch && Instant::now() >= worker.next_watch {
                    let message = worker.watch_cycle();
                    worker.next_watch =
                        Instant::now() + Duration::from_secs(watch_interval_secs());
                    send(Event::Update { snapshot: worker.snapshot(), message });
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Strings (server/status messages from core stay English)
// ---------------------------------------------------------------------------

struct Strings {
    title: &'static str,
    warning: &'static str,
    dry_run: &'static str,
    not_logged_in: &'static str,
    claimed: &'static str,
    not_claimed: &'static str,
    available: &'static str,
    not_yet: &'static str,
    pack_unknown: &'static str,
    claim: &'static str,
    check: &'static str,
    claim_all: &'static str,
    watch: &'static str,
    number: &'static str,
    label: &'static str,
    send_otp: &'static str,
    otp: &'static str,
    verify: &'static str,
    different_number: &'static str,
    back: &'static str,
    add_account: &'static str,
    accounts: &'static str,
    history: &'static str,
    no_history: &'static str,
    settings: &'static str,
    quit: &'static str,
    logout: &'static str,
    remove_account: &'static str,
    logout_all: &'static str,
    working: &'static str,
    close_title: &'static str,
    close_body: &'static str,
    keep_background: &'static str,
    cancel: &'static str,
    remember: &'static str,
    close_ask: &'static str,
    close_quit: &'static str,
    close_background: &'static str,
    language: &'static str,
    remove_title: &'static str,
    remove_body: &'static str,
    remove: &'static str,
    logout_all_title: &'static str,
    logout_all_body: &'static str,
    also_history: &'static str,
    delete_everything: &'static str,
    tray_open: &'static str,
    tray_claim: &'static str,
    tray_watch: &'static str,
}

fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &Strings {
            title: "Ncell Daily Free 100MB",
            warning: ONE_SESSION_WARNING,
            dry_run: "Dry run: check only, claiming is disabled.",
            not_logged_in: "Not logged in",
            claimed: "Claimed today",
            not_claimed: "Not claimed today yet",
            available: "Pack available",
            not_yet: "Pack not in catalog yet",
            pack_unknown: "Pack status unknown — press Check",
            claim: "Claim",
            check: "Check",
            claim_all: "Claim all",
            watch: "Watch: auto-claim every 30 min until claimed today",
            number: "Ncell number",
            label: "Label (optional, e.g. Mom)",
            send_otp: "Send OTP",
            otp: "OTP code",
            verify: "Verify OTP",
            different_number: "Use a different number",
            back: "Back",
            add_account: "Add account (OTP)",
            accounts: "Accounts",
            history: "History",
            no_history: "No claim history yet.",
            settings: "Settings",
            quit: "Quit",
            logout: "Log out (delete tokens)",
            remove_account: "Remove account…",
            logout_all: "Logout all / delete all saved data…",
            working: "Working…",
            close_title: "Close Ncell Free 100MB?",
            close_body: "Quit stops everything, including watch. Keeping it running in the \
                         background hides the window to the system tray and watch/auto-claim \
                         continues.",
            keep_background: "Keep running in background",
            cancel: "Cancel",
            remember: "Remember my choice",
            close_ask: "Ask every time",
            close_quit: "Quit",
            close_background: "Keep running in background",
            language: "Language / भाषा",
            remove_title: "Remove this account?",
            remove_body: "The number, label, saved tokens and claimed-today record are deleted. \
                          Claim history is kept.",
            remove: "Remove account",
            logout_all_title: "Logout all / delete all saved data?",
            logout_all_body: "Every saved account and token is deleted and the state file is \
                              removed. App settings (language, close behaviour) are kept.",
            also_history: "Also delete claim history",
            delete_everything: "Delete everything",
            tray_open: "Open",
            tray_claim: "Claim now",
            tray_watch: "Watch (auto-claim)",
        },
        Lang::Ne => &Strings {
            title: "एनसेल दैनिक निःशुल्क 100MB",
            warning: "चेतावनी: एनसेलले एउटा नम्बरमा एउटा मात्र सत्र दिन्छ; यो लगइनले तपाईंको फोन एप लगआउट गर्छ।",
            dry_run: "ड्राइ रन: जाँच मात्र, दाबी बन्द छ।",
            not_logged_in: "लगइन गरिएको छैन",
            claimed: "आज दाबी भइसक्यो",
            not_claimed: "आज अझै दाबी भएको छैन",
            available: "प्याक उपलब्ध छ",
            not_yet: "प्याक अझै क्याटलगमा छैन",
            pack_unknown: "प्याक स्थिति थाहा छैन — जाँच थिच्नुहोस्",
            claim: "दाबी गर्नुहोस्",
            check: "जाँच गर्नुहोस्",
            claim_all: "सबै दाबी गर्नुहोस्",
            watch: "वाच: आज दाबी नभएसम्म हरेक ३० मिनेटमा स्वतः दाबी",
            number: "एनसेल नम्बर",
            label: "नाम (ऐच्छिक, जस्तै आमा)",
            send_otp: "OTP पठाउनुहोस्",
            otp: "OTP कोड",
            verify: "OTP प्रमाणित गर्नुहोस्",
            different_number: "अर्को नम्बर प्रयोग गर्नुहोस्",
            back: "पछाडि",
            add_account: "खाता थप्नुहोस् (OTP)",
            accounts: "खाताहरू",
            history: "इतिहास",
            no_history: "दाबी इतिहास छैन।",
            settings: "सेटिङ",
            quit: "बन्द गर्नुहोस्",
            logout: "लगआउट (टोकन मेटाउनुहोस्)",
            remove_account: "खाता हटाउनुहोस्…",
            logout_all: "सबै लगआउट / सबै डाटा मेटाउनुहोस्…",
            working: "काम हुँदैछ…",
            close_title: "एनसेल निःशुल्क 100MB बन्द गर्ने?",
            close_body: "बन्द गर्दा वाचसहित सबै रोकिन्छ। पृष्ठभूमिमा चलाइराख्दा झ्याल सिस्टम ट्रेमा लुक्छ र वाच/स्वतः दाबी चलिरहन्छ।",
            keep_background: "पृष्ठभूमिमा चलाइराख्नुहोस्",
            cancel: "रद्द गर्नुहोस्",
            remember: "मेरो रोजाइ सम्झनुहोस्",
            close_ask: "हरेक पटक सोध्नुहोस्",
            close_quit: "बन्द गर्नुहोस्",
            close_background: "पृष्ठभूमिमा चलाइराख्नुहोस्",
            language: "Language / भाषा",
            remove_title: "यो खाता हटाउने?",
            remove_body: "नम्बर, नाम, बचत टोकन र आजको दाबी रेकर्ड मेटिन्छ। दाबी इतिहास रहन्छ।",
            remove: "खाता हटाउनुहोस्",
            logout_all_title: "सबै लगआउट / सबै डाटा मेटाउने?",
            logout_all_body: "सबै बचत खाता र टोकन मेटिन्छ र स्टेट फाइल हटाइन्छ। एप सेटिङ (भाषा, बन्द गर्ने व्यवहार) रहन्छ।",
            also_history: "दाबी इतिहास पनि मेटाउनुहोस्",
            delete_everything: "सबै मेटाउनुहोस्",
            tray_open: "खोल्नुहोस्",
            tray_claim: "अहिले दाबी गर्नुहोस्",
            tray_watch: "वाच (स्वतः दाबी)",
        },
    }
}

// ---------------------------------------------------------------------------
// Tray
// ---------------------------------------------------------------------------

enum TrayAction {
    Open,
    Claim,
    WatchToggle,
    Quit,
}

struct Tray {
    _icon: tray_icon::TrayIcon,
    watch_item: tray_icon::menu::CheckMenuItem,
}

/// Simple generated icon: green disc with a white ring (no asset file).
fn icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let dist = (dx * dx + dy * dy).sqrt() / center; // 0..1 at edge
            let px = &mut rgba[((y * size + x) * 4) as usize..][..4];
            if dist <= 0.96 {
                if (0.55..=0.72).contains(&dist) || dist <= 0.22 {
                    px.copy_from_slice(&[255, 255, 255, 255]); // white ring + dot
                } else {
                    px.copy_from_slice(&[26, 127, 55, 255]); // green
                }
            }
        }
    }
    rgba
}

fn build_tray(
    lang: Lang,
    watch_on: bool,
    action_tx: Sender<TrayAction>,
    ctx: egui::Context,
) -> Option<Tray> {
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    let s = strings(lang);
    let menu = Menu::new();
    let open = MenuItem::with_id("open", s.tray_open, true, None);
    let claim = MenuItem::with_id("claim", s.tray_claim, true, None);
    let watch_item = CheckMenuItem::with_id("watch", s.tray_watch, true, watch_on, None);
    let quit = MenuItem::with_id("quit", s.quit, true, None);
    menu.append_items(&[
        &open,
        &claim,
        &watch_item,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .ok()?;

    // Menu + icon clicks wake the (possibly hidden) window via ctx.
    {
        let tx = action_tx.clone();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let action = match event.id().0.as_str() {
                "open" => Some(TrayAction::Open),
                "claim" => Some(TrayAction::Claim),
                "watch" => Some(TrayAction::WatchToggle),
                "quit" => Some(TrayAction::Quit),
                _ => None,
            };
            if let Some(action) = action {
                let _ = tx.send(action);
                ctx.request_repaint();
            }
        })));
    }
    {
        let tx = action_tx;
        let ctx = ctx.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
            if let tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(TrayAction::Open);
                ctx.request_repaint();
            }
        }));
    }

    let icon = tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    let tray = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(s.title)
        .with_icon(icon)
        .build()
        .ok()?;
    Some(Tray { _icon: tray, watch_item })
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

#[derive(PartialEq)]
enum Dialog {
    None,
    Close,
    Remove,
    LogoutAll,
    Settings,
}

struct App {
    cmd_tx: Option<Sender<Cmd>>,
    event_rx: Option<Receiver<Event>>,
    tray_rx: Receiver<TrayAction>,
    worker: Option<std::thread::JoinHandle<()>>,
    tray: Option<Tray>,
    snapshot: Snapshot,
    message: String,
    busy: bool,
    dry_run: bool,
    state_path: PathBuf,
    settings: Settings,
    number: String,
    label: String,
    otp: String,
    adding_account: bool,
    show_history: bool,
    dialog: Dialog,
    remember_close: bool,
    logout_all_history: bool,
    force_quit: bool,
    hidden: bool,
    error: Option<String>,
}

impl App {
    fn send(&mut self, cmd: Cmd) {
        if let Some(tx) = &self.cmd_tx {
            self.busy = true;
            let _ = tx.send(cmd);
        }
    }

    fn save_settings(&self) {
        save_settings(&self.state_path, &self.settings);
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_to_background(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if self.tray.is_none() {
            // No tray on this desktop: tell the user how to get back.
            notify(
                "Ncell Free 100MB still running",
                "Watch/auto-claim continues in the background. Relaunch the program to \
                 reopen the window, or run it with --quit to stop.",
            );
            self.message =
                "Running in background (no system tray here). Relaunch to reopen, --quit to stop."
                    .to_string();
        }
    }

    fn quit_now(&mut self, ctx: &egui::Context) {
        self.force_quit = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx.request_repaint();
    }

    /// Drain worker/tray events; intercept window-close requests.
    fn logic(&mut self, ctx: &egui::Context) {
        let events: Vec<Event> = match &self.event_rx {
            Some(rx) => rx.try_iter().collect(),
            None => Vec::new(),
        };
        {
            for event in events {
                match event {
                    Event::Update { snapshot, message } => {
                        self.busy = false;
                        if let Some(message) = message {
                            self.message = message;
                        }
                        if snapshot.otp_sent_to.is_none() {
                            self.otp.clear();
                        }
                        if let Some(tray) = &self.tray {
                            tray.watch_item.set_checked(snapshot.watch);
                        }
                        self.snapshot = snapshot;
                    }
                    Event::ShowWindow => self.show_window(ctx),
                    Event::QuitApp => self.quit_now(ctx),
                }
            }
        }
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::Open => self.show_window(ctx),
                TrayAction::Claim => {
                    if !self.busy {
                        self.send(Cmd::Claim);
                    }
                }
                TrayAction::WatchToggle => {
                    let enabled = !self.snapshot.watch;
                    self.send(Cmd::SetWatch(enabled));
                }
                TrayAction::Quit => self.quit_now(ctx),
            }
        }

        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && !self.force_quit && self.error.is_none() {
            match self.settings.close_action {
                CloseAction::Quit => {} // let it close
                CloseAction::Background => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.hide_to_background(ctx);
                }
                CloseAction::Ask => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.remember_close = false;
                    self.dialog = Dialog::Close;
                }
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Closing/quit stops everything, including the watch thread.
        // An in-flight network call finishes first (ureq times out
        // after 25s) so a token rotation or claim is not cut in half.
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(Cmd::Shutdown);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        App::logic(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        App::logic(self, &ctx);
        let s = strings(self.settings.lang);

        // Footer pinned to the bottom: secondary actions only.
        if self.error.is_none() {
            egui::Panel::bottom("footer")
                .frame(
                    egui::Frame::central_panel(ui.style())
                        .inner_margin(egui::Margin::symmetric(20, 12)),
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.accounts_menu(ui, s);
                        if ui.selectable_label(self.show_history, s.history).clicked() {
                            self.show_history = !self.show_history;
                        }
                        if ui.button(s.settings).clicked() {
                            self.dialog = Dialog::Settings;
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button(s.quit).clicked() {
                                    self.quit_now(&ctx);
                                }
                            },
                        );
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin::same(20)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);

                // Title + language toggle.
                ui.horizontal(|ui| {
                    ui.heading(s.title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let other = match self.settings.lang {
                            Lang::En => "नेपाली",
                            Lang::Ne => "English",
                        };
                        if ui.small_button(other).clicked() {
                            self.settings.lang = match self.settings.lang {
                                Lang::En => Lang::Ne,
                                Lang::Ne => Lang::En,
                            };
                            self.save_settings();
                        }
                    });
                });

                if let Some(error) = self.error.clone() {
                    ui.add_space(12.0);
                    ui.label(error);
                    ui.add_space(12.0);
                    if ui.button(s.quit).clicked() {
                        self.quit_now(&ctx);
                    }
                    return;
                }

                let active = self.snapshot.active().cloned();
                let logged_in = active.as_ref().map(|a| a.logged_in).unwrap_or(false);
                let show_login =
                    self.adding_account || self.snapshot.needs_login || !logged_in;

                // Status line.
                let status = match &active {
                    Some(a) if a.logged_in && !self.snapshot.needs_login => {
                        let who = if a.label.is_empty() {
                            a.masked.clone()
                        } else {
                            format!("{} ({})", a.label, a.masked)
                        };
                        let claimed = if a.claimed_today { s.claimed } else { s.not_claimed };
                        let pack = match self.snapshot.pack_available {
                            Some(true) => {
                                if self.snapshot.pack_title.is_empty() {
                                    s.available.to_string()
                                } else {
                                    format!("{}: {}", s.available, self.snapshot.pack_title)
                                }
                            }
                            Some(false) => s.not_yet.to_string(),
                            None => s.pack_unknown.to_string(),
                        };
                        format!("{who} · {claimed} · {pack}")
                    }
                    Some(a) => format!(
                        "{} · {}",
                        if a.label.is_empty() {
                            a.masked.clone()
                        } else {
                            format!("{} ({})", a.label, a.masked)
                        },
                        s.not_logged_in
                    ),
                    None => s.not_logged_in.to_string(),
                };
                ui.label(egui::RichText::new(status).weak());
                if self.dry_run {
                    ui.label(egui::RichText::new(s.dry_run).weak());
                }
                ui.add_space(6.0);

                if show_login {
                    self.login_ui(ui, s, active.as_ref());
                } else {
                    self.claim_ui(ui, s);
                }

                // Message + results.
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if self.busy {
                        ui.spinner();
                        ui.label(s.working);
                    }
                });
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
                for line in &self.snapshot.results {
                    if *line != self.message {
                        ui.label(egui::RichText::new(line).small().weak());
                    }
                }

                if self.show_history {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(s.history).strong());
                    egui::ScrollArea::vertical()
                        .max_height(130.0)
                        .show(ui, |ui| {
                            if self.snapshot.history.is_empty() {
                                ui.label(egui::RichText::new(s.no_history).weak());
                            }
                            for line in self.snapshot.history.iter().rev() {
                                ui.label(egui::RichText::new(line).small());
                            }
                        });
                }

            });

        self.dialogs(&ctx, s);
    }
}

impl App {
    fn claim_ui(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let claimed_today = self
            .snapshot
            .active()
            .map(|a| a.claimed_today)
            .unwrap_or(false);
        let claim_enabled = !self.busy && !self.dry_run;
        let primary = egui::Button::new(
            egui::RichText::new(if claimed_today {
                format!("{} ✓", s.claimed)
            } else {
                s.claim.to_string()
            })
            .size(17.0),
        )
        .fill(ui.visuals().selection.bg_fill)
        .min_size(egui::vec2(ui.available_width(), 46.0));
        if ui.add_enabled(claim_enabled, primary).clicked() {
            self.send(Cmd::Claim);
        }
        ui.horizontal(|ui| {
            let half = (ui.available_width() - 8.0) / 2.0;
            if ui
                .add_enabled(
                    !self.busy,
                    egui::Button::new(s.check).min_size(egui::vec2(half, 34.0)),
                )
                .clicked()
            {
                self.send(Cmd::Check);
            }
            if ui
                .add_enabled(
                    !self.busy,
                    egui::Button::new(s.claim_all).min_size(egui::vec2(half, 34.0)),
                )
                .clicked()
            {
                self.send(Cmd::ClaimAll);
            }
        });
        let mut watch = self.snapshot.watch;
        if ui
            .add_enabled(!self.busy, egui::Checkbox::new(&mut watch, s.watch))
            .changed()
        {
            self.send(Cmd::SetWatch(watch));
        }
    }

    fn login_ui(&mut self, ui: &mut egui::Ui, s: &Strings, active: Option<&AccountInfo>) {
        ui.label(egui::RichText::new(s.warning).small().weak());
        ui.add_space(2.0);
        if self.snapshot.otp_sent_to.is_none() {
            if self.number.is_empty() {
                if let Some(a) = active {
                    if !self.adding_account {
                        self.number = a.msisdn.clone();
                    }
                }
            }
            ui.label(s.number);
            let number_edit = ui.add_enabled(
                !self.busy,
                egui::TextEdit::singleline(&mut self.number)
                    .hint_text("98XXXXXXXX")
                    .desired_width(f32::INFINITY),
            );
            ui.label(s.label);
            ui.add_enabled(
                !self.busy,
                egui::TextEdit::singleline(&mut self.label).desired_width(f32::INFINITY),
            );
            let send = egui::Button::new(egui::RichText::new(s.send_otp).size(16.0))
                .fill(ui.visuals().selection.bg_fill)
                .min_size(egui::vec2(ui.available_width(), 42.0));
            let enter = number_edit.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(!self.busy, send).clicked() || (enter && !self.busy) {
                let (msisdn, label) = (self.number.clone(), self.label.clone());
                self.send(Cmd::SendOtp { msisdn, label });
            }
            if self.adding_account
                && active.map(|a| a.logged_in).unwrap_or(false)
                && ui.button(s.back).clicked()
            {
                self.adding_account = false;
            }
        } else {
            ui.label(s.otp);
            let otp_edit = ui.add_enabled(
                !self.busy,
                egui::TextEdit::singleline(&mut self.otp)
                    .password(true)
                    .hint_text("123456")
                    .desired_width(f32::INFINITY),
            );
            let verify = egui::Button::new(egui::RichText::new(s.verify).size(16.0))
                .fill(ui.visuals().selection.bg_fill)
                .min_size(egui::vec2(ui.available_width(), 42.0));
            let enter =
                otp_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(!self.busy, verify).clicked() || (enter && !self.busy) {
                let otp = self.otp.clone();
                self.send(Cmd::ValidateOtp { otp });
                self.adding_account = false;
            }
            if ui.button(s.different_number).clicked() {
                self.send(Cmd::CancelLogin);
            }
        }
    }

    fn accounts_menu(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let mut action: Option<Cmd> = None;
        let mut add_account = false;
        let mut dialog: Option<Dialog> = None;
        ui.menu_button(s.accounts, |ui| {
            for account in &self.snapshot.accounts {
                let text = format!(
                    "{}{}{}",
                    if account.active { "✓ " } else { "" },
                    if account.label.is_empty() {
                        account.masked.clone()
                    } else {
                        format!("{} ({})", account.label, account.masked)
                    },
                    if account.claimed_today { " ✓" } else { "" },
                );
                if ui.button(text).clicked() {
                    action = Some(Cmd::Switch(account.msisdn.clone()));
                    self.adding_account = false;
                    ui.close();
                }
            }
            if !self.snapshot.accounts.is_empty() {
                ui.separator();
            }
            if ui.button(s.add_account).clicked() {
                add_account = true;
                ui.close();
            }
            let has_active = self.snapshot.active().is_some();
            if ui
                .add_enabled(has_active && !self.busy, egui::Button::new(s.logout))
                .clicked()
            {
                action = Some(Cmd::Logout);
                ui.close();
            }
            if ui
                .add_enabled(has_active && !self.busy, egui::Button::new(s.remove_account))
                .clicked()
            {
                dialog = Some(Dialog::Remove);
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.snapshot.accounts.is_empty() && !self.busy,
                    egui::Button::new(s.logout_all),
                )
                .clicked()
            {
                self.logout_all_history = false;
                dialog = Some(Dialog::LogoutAll);
                ui.close();
            }
        });
        if add_account {
            self.adding_account = true;
            self.number.clear();
            self.label.clear();
        }
        if let Some(dialog) = dialog {
            self.dialog = dialog;
        }
        if let Some(cmd) = action {
            self.send(cmd);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, s: &Strings) {
        match self.dialog {
            Dialog::None => {}
            Dialog::Close => {
                egui::Modal::new(egui::Id::unique("close-dialog")).show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.heading(s.close_title);
                    ui.label(s.close_body);
                    ui.checkbox(&mut self.remember_close, s.remember);
                    ui.add_space(6.0);
                    let width = ui.available_width();
                    if ui
                        .add(egui::Button::new(s.keep_background).min_size(egui::vec2(width, 36.0)))
                        .clicked()
                    {
                        if self.remember_close {
                            self.settings.close_action = CloseAction::Background;
                            self.save_settings();
                        }
                        self.dialog = Dialog::None;
                        self.hide_to_background(ctx);
                    }
                    if ui
                        .add(egui::Button::new(s.quit).min_size(egui::vec2(width, 36.0)))
                        .clicked()
                    {
                        if self.remember_close {
                            self.settings.close_action = CloseAction::Quit;
                            self.save_settings();
                        }
                        self.dialog = Dialog::None;
                        self.quit_now(ctx);
                    }
                    if ui
                        .add(egui::Button::new(s.cancel).min_size(egui::vec2(width, 36.0)))
                        .clicked()
                    {
                        self.dialog = Dialog::None;
                    }
                });
            }
            Dialog::Remove => {
                egui::Modal::new(egui::Id::unique("remove-dialog")).show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.heading(s.remove_title);
                    if let Some(a) = self.snapshot.active() {
                        ui.label(format!(
                            "{} ({})",
                            if a.label.is_empty() { a.masked.clone() } else { a.label.clone() },
                            a.masked
                        ));
                    }
                    ui.label(s.remove_body);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(s.remove).clicked() {
                            self.dialog = Dialog::None;
                            self.send(Cmd::RemoveAccount);
                        }
                        if ui.button(s.cancel).clicked() {
                            self.dialog = Dialog::None;
                        }
                    });
                });
            }
            Dialog::LogoutAll => {
                egui::Modal::new(egui::Id::unique("logout-all-dialog")).show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.heading(s.logout_all_title);
                    ui.label(s.logout_all_body);
                    ui.checkbox(&mut self.logout_all_history, s.also_history);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(s.delete_everything).clicked() {
                            let clear_history = self.logout_all_history;
                            self.dialog = Dialog::None;
                            self.adding_account = false;
                            self.send(Cmd::LogoutAll { clear_history });
                        }
                        if ui.button(s.cancel).clicked() {
                            self.dialog = Dialog::None;
                        }
                    });
                });
            }
            Dialog::Settings => {
                egui::Modal::new(egui::Id::unique("settings-dialog")).show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.heading(s.settings);
                    ui.label(s.close_title);
                    for (action, text) in [
                        (CloseAction::Ask, s.close_ask),
                        (CloseAction::Quit, s.close_quit),
                        (CloseAction::Background, s.close_background),
                    ] {
                        if ui
                            .radio(self.settings.close_action == action, text)
                            .clicked()
                        {
                            self.settings.close_action = action;
                            self.save_settings();
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(s.language);
                    ui.horizontal(|ui| {
                        if ui.radio(self.settings.lang == Lang::En, "English").clicked() {
                            self.settings.lang = Lang::En;
                            self.save_settings();
                        }
                        if ui.radio(self.settings.lang == Lang::Ne, "नेपाली").clicked() {
                            self.settings.lang = Lang::Ne;
                            self.save_settings();
                        }
                    });
                    ui.add_space(6.0);
                    if ui.button(s.back).clicked() {
                        self.dialog = Dialog::None;
                    }
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

fn main() {
    let args = match parse_args() {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if args.self_test {
        match ncell_claim_core::self_test() {
            Ok(count) => {
                println!("Self-test passed ({count} checks, offline, no network)");
                return;
            }
            Err(failed) => {
                eprintln!("Self-test FAILED: checks {failed:?}");
                std::process::exit(1);
            }
        }
    }

    let state_path = args.state.clone().unwrap_or_else(default_state_path);
    if args.quit {
        std::process::exit(quit_running_instance(&state_path));
    }

    let settings = load_settings(&state_path);

    // One process at a time (token rotation must not race). A second
    // launch asks the running instance to reopen its window.
    let _lock = match FileLock::acquire(&state_path) {
        Ok(lock) => lock,
        Err(_) => {
            match write_command(&state_path, "show") {
                Ok(()) => println!(
                    "Already running: asked the existing instance to reopen its window. \
                     (If the TUI is running instead, close it first.)"
                ),
                Err(e) => eprintln!("{e}"),
            }
            return;
        }
    };
    // A command file left by a previous run must not act on this one.
    let _ = std::fs::remove_file(sibling(&state_path, "gui-command.json"));

    let (store, error) = match Store::load(state_path.clone()) {
        Ok(store) => (Some(store), None),
        Err(e) => (None, Some(e.to_string())),
    };

    let viewport = egui::ViewportBuilder::default()
        .with_title(strings(settings.lang).title)
        .with_app_id("ncell-free-100mb-claim")
        .with_inner_size([400.0, 560.0])
        .with_min_inner_size([360.0, 480.0])
        .with_resizable(false)
        .with_icon(egui::IconData {
            rgba: icon_rgba(64),
            width: 64,
            height: 64,
        });
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };

    let dry_run = args.dry_run;
    let result = eframe::run_native(
        "Ncell Free 100MB Claim",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::System);
            for theme in [egui::Theme::Dark, egui::Theme::Light] {
                cc.egui_ctx.style_mut_of(theme, |style| {
                    style.visuals.window_shadow = egui::epaint::Shadow::NONE;
                    style.visuals.popup_shadow = egui::epaint::Shadow::NONE;
                    style.spacing.button_padding = egui::vec2(12.0, 7.0);
                });
            }

            let (tray_tx, tray_rx) = channel::<TrayAction>();
            let (cmd_tx, event_rx, worker) = match store {
                Some(store) => {
                    let (cmd_tx, cmd_rx) = channel::<Cmd>();
                    let (event_tx, event_rx) = channel::<Event>();
                    let worker = Worker {
                        store,
                        pending: None,
                        watch: args.watch,
                        next_watch: Instant::now() + Duration::from_secs(2),
                        needs_login: args.login,
                        pack_available: None,
                        pack_title: String::new(),
                        results: Vec::new(),
                        dry_run: args.dry_run,
                        force: args.force,
                        command_path: sibling(&state_path, "gui-command.json"),
                        last_command_nonce: String::new(),
                    };
                    let ctx = cc.egui_ctx.clone();
                    let handle =
                        std::thread::spawn(move || worker_loop(worker, cmd_rx, event_tx, ctx));
                    (Some(cmd_tx), Some(event_rx), Some(handle))
                }
                None => (None, None, None),
            };

            let tray = if error.is_none() {
                build_tray(settings.lang, args.watch, tray_tx, cc.egui_ctx.clone())
            } else {
                None
            };

            Ok(Box::new(App {
                cmd_tx,
                event_rx,
                tray_rx,
                worker,
                tray,
                snapshot: Snapshot::default(),
                message: if dry_run {
                    strings(settings.lang).dry_run.to_string()
                } else {
                    String::new()
                },
                busy: false,
                dry_run,
                state_path,
                settings,
                number: String::new(),
                label: String::new(),
                otp: String::new(),
                adding_account: false,
                show_history: false,
                dialog: Dialog::None,
                remember_close: false,
                logout_all_history: false,
                force_quit: false,
                hidden: false,
                error,
            }))
        }),
    );
    if let Err(e) = result {
        eprintln!("Cannot open window: {e}");
        std::process::exit(1);
    }
}
