//! Terminal UI for the claim-only Ncell daily free 100MB tool.
//!
//! Clean line-based menu (no TUI framework: smaller binary, works over
//! SSH and in any terminal). Multi-account with labels, claim-all, claim
//! history, watch/auto-claim every 30 minutes. When stdin is not a
//! terminal it runs one claim-all pass and exits (cron-friendly), with
//! the Python script's exit codes: 0 claimed/already/dry-run match,
//! 2 pack not found or tie, 3 login needed, 1 other error.
//!
//! Flags: --dry-run --login --force --watch --self-test --state PATH
//!
//! Logout comes in three strengths (menu 8/9/10): log out the active
//! account (delete its tokens), remove the active account entirely,
//! and logout-all / delete-all-saved-data with confirmation (claim
//! history only if separately confirmed). OTP entry hides echo on a
//! real terminal (termios / console mode via FFI, no extra crate).

use ncell_claim_core::client::{
    all_claimed_today, check_account, claim_account, claim_all, logout, send_otp, validate_otp,
    AccountOutcome,
};
use ncell_claim_core::state::{default_state_path, FileLock, Store};
use ncell_claim_core::{
    mask_msisdn, nepal_today, watch_interval_secs, ClaimError, ONE_SESSION_WARNING,
};
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Args {
    dry_run: bool,
    login: bool,
    force: bool,
    watch: bool,
    self_test: bool,
    state: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        dry_run: false,
        login: false,
        force: false,
        watch: false,
        self_test: false,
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
            "--state" => {
                let value = iter.next().ok_or("--state needs a path")?;
                args.state = Some(PathBuf::from(value));
            }
            "--help" | "-h" => {
                println!(
                    "ncell-claim-tui -- claim Ncell's daily free Rs. 0 / 100MB pack (terminal UI)\n\
                     \n\
                     Flags:\n\
                     \x20 --dry-run     check only, never subscribe\n\
                     \x20 --login       force a fresh OTP login first, then continue\n\
                     \x20 --force       ignore the local already-claimed-today record\n\
                     \x20 --watch       check/claim every 30 min until claimed today, then exit\n\
                     \x20 --state PATH  state file (default: platform state dir, or $NCELL_CLAIM_STATE)\n\
                     \x20 --self-test   offline matcher checks, exit nonzero on failure\n\
                     \n\
                     Without a terminal (cron), runs one claim-all pass and exits:\n\
                     0 claimed/already/dry-run match, 2 not found/tie, 3 login needed, 1 error.\n\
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

fn prompt(label: &str) -> String {
    print!("{label}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().to_string()
}

/// Prompt with terminal echo disabled (for the OTP), restored even
/// on error. Falls back to a visible prompt when stdin is not a
/// terminal or the platform call fails. The OTP is never stored or
/// logged either way.
fn prompt_secret(label: &str) -> String {
    print!("{label}");
    let _ = std::io::stdout().flush();
    let _echo = echo_off::EchoOff::new();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    drop(_echo);
    println!();
    line.trim().to_string()
}

/// RAII terminal-echo switch, std-only FFI like the core file lock.
mod echo_off {
    pub struct EchoOff {
        #[cfg(unix)]
        saved: Option<[u8; 256]>,
        #[cfg(windows)]
        saved: Option<u32>,
    }

    impl EchoOff {
        pub fn new() -> Self {
            use std::io::IsTerminal;
            if !std::io::stdin().is_terminal() {
                return EchoOff {
                    #[cfg(unix)]
                    saved: None,
                    #[cfg(windows)]
                    saved: None,
                };
            }
            #[cfg(unix)]
            {
                // tcgetattr/tcsetattr on an opaque termios buffer;
                // only the ECHO bit of c_lflag is touched. Offsets:
                // Linux c_lflag is the 4th u32 (byte 12); macOS
                // tcflag_t is u64, so c_lflag is at byte 24.
                extern "C" {
                    fn tcgetattr(fd: i32, termios: *mut u8) -> i32;
                    fn tcsetattr(fd: i32, action: i32, termios: *const u8) -> i32;
                }
                const TCSANOW: i32 = 0;
                let mut saved = [0u8; 256];
                if unsafe { tcgetattr(0, saved.as_mut_ptr()) } != 0 {
                    return EchoOff { saved: None };
                }
                let mut modified = saved;
                #[cfg(target_os = "macos")]
                {
                    let lflag = u64::from_ne_bytes(modified[24..32].try_into().unwrap());
                    modified[24..32].copy_from_slice(&(lflag & !0x8u64).to_ne_bytes());
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let lflag = u32::from_ne_bytes(modified[12..16].try_into().unwrap());
                    modified[12..16].copy_from_slice(&(lflag & !0o10u32).to_ne_bytes());
                }
                if unsafe { tcsetattr(0, TCSANOW, modified.as_ptr()) } != 0 {
                    return EchoOff { saved: None };
                }
                EchoOff { saved: Some(saved) }
            }
            #[cfg(windows)]
            {
                extern "system" {
                    fn GetStdHandle(which: i32) -> *mut std::ffi::c_void;
                    fn GetConsoleMode(handle: *mut std::ffi::c_void, mode: *mut u32) -> i32;
                    fn SetConsoleMode(handle: *mut std::ffi::c_void, mode: u32) -> i32;
                }
                const STD_INPUT_HANDLE: i32 = -10;
                const ENABLE_ECHO_INPUT: u32 = 0x0004;
                unsafe {
                    let handle = GetStdHandle(STD_INPUT_HANDLE);
                    let mut mode = 0u32;
                    if handle.is_null() || GetConsoleMode(handle, &mut mode) == 0 {
                        return EchoOff { saved: None };
                    }
                    if SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) == 0 {
                        return EchoOff { saved: None };
                    }
                    EchoOff { saved: Some(mode) }
                }
            }
            #[cfg(not(any(unix, windows)))]
            {
                EchoOff {}
            }
        }
    }

    impl Drop for EchoOff {
        fn drop(&mut self) {
            #[cfg(unix)]
            if let Some(saved) = self.saved {
                extern "C" {
                    fn tcsetattr(fd: i32, action: i32, termios: *const u8) -> i32;
                }
                unsafe { tcsetattr(0, 0, saved.as_ptr()) };
            }
            #[cfg(windows)]
            if let Some(mode) = self.saved {
                extern "system" {
                    fn GetStdHandle(which: i32) -> *mut std::ffi::c_void;
                    fn SetConsoleMode(handle: *mut std::ffi::c_void, mode: u32) -> i32;
                }
                unsafe {
                    let handle = GetStdHandle(-10);
                    if !handle.is_null() {
                        SetConsoleMode(handle, mode);
                    }
                }
            }
        }
    }
}

/// OTP login flow (add account or re-login). Shows the one-session
/// warning before sending the OTP, as required.
fn login_flow(store: &mut Store) -> Result<(), ClaimError> {
    println!("{ONE_SESSION_WARNING}");
    let default = store
        .active_index()
        .map(|idx| store.accounts[idx].msisdn.clone())
        .unwrap_or_default();
    let label = prompt("Label (optional, e.g. Mom): ");
    let entered = if default.is_empty() {
        prompt("Ncell number: ")
    } else {
        let entered = prompt(&format!("Ncell number [{default}]: "));
        if entered.is_empty() {
            default
        } else {
            entered
        }
    };
    let pending = send_otp(store, &entered, &label)?;
    // Echo is hidden on a real terminal; OTP is never stored/logged.
    let otp = prompt_secret(&format!("OTP sent to {}: ", mask_msisdn(&pending.msisdn)));
    let idx = validate_otp(store, &pending, &otp)?;
    println!(
        "Logged in as {}; tokens saved to {}",
        mask_msisdn(&store.accounts[idx].msisdn),
        store.path.display()
    );
    Ok(())
}

fn print_outcomes(outcomes: &[AccountOutcome]) {
    for outcome in outcomes {
        println!("{}", outcome.display_line());
    }
}

/// Worst exit code across outcomes (login needed > failed > not found).
fn outcomes_exit_code(outcomes: &[AccountOutcome]) -> i32 {
    if outcomes.iter().all(|o| o.ok()) {
        return 0;
    }
    for code in [3, 1, 2] {
        if outcomes.iter().any(|o| o.exit_code() == code) {
            return code;
        }
    }
    1
}

fn status_lines(store: &Store) -> Vec<String> {
    let mut lines = vec![format!("Today (Nepal): {}", nepal_today())];
    if store.accounts.is_empty() {
        lines.push("No accounts yet. Log in with OTP.".to_string());
    }
    for account in &store.accounts {
        let active = if account.msisdn == store.active_msisdn { "*" } else { " " };
        let login = if account.logged_in() { "logged in" } else { "not logged in" };
        let claimed = if account.claimed_today() {
            "claimed today"
        } else {
            "not claimed today"
        };
        lines.push(format!(
            "{active} {} - {login}, {claimed}",
            account.display_name()
        ));
    }
    lines
}

/// Blocking watch loop (--watch): claim-all every interval until every
/// logged-in account has claimed today. First cycle runs immediately.
fn watch_loop(store: &Arc<Mutex<Store>>, force: bool, dry_run: bool) -> i32 {
    println!(
        "Watch: checking every {} min until claimed today. Ctrl-C to stop.",
        watch_interval_secs() / 60
    );
    loop {
        let outcomes = {
            let mut store = store.lock().unwrap();
            if store.accounts.iter().all(|a| !a.logged_in()) {
                eprintln!("No saved login. Run once interactively to do the OTP login.");
                return 3;
            }
            claim_all(&mut store, force, dry_run)
        };
        print_outcomes(&outcomes);
        {
            let store = store.lock().unwrap();
            if !dry_run && all_claimed_today(&store) {
                println!("All accounts claimed today. Watch stopped.");
                return 0;
            }
        }
        std::thread::sleep(Duration::from_secs(watch_interval_secs()));
    }
}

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
    let _lock = match FileLock::acquire(&state_path) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let store = match Store::load(state_path) {
        Ok(store) => Arc::new(Mutex::new(store)),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let interactive = std::io::stdin().is_terminal();

    // Fresh OTP login first when asked, or when there is no usable login
    // and we can prompt for one.
    let needs_login = {
        let store = store.lock().unwrap();
        args.login || store.accounts.iter().all(|a| !a.logged_in())
    };
    if needs_login {
        if !interactive {
            eprintln!("No saved login. Run once interactively (e.g. with --dry-run) to do the OTP login.");
            std::process::exit(3);
        }
        let mut guard = store.lock().unwrap();
        if let Err(e) = login_flow(&mut guard) {
            eprintln!("{e}");
            std::process::exit(e.exit_code());
        }
    }

    if args.watch {
        std::process::exit(watch_loop(&store, args.force, args.dry_run));
    }

    if !interactive {
        // Cron mode: one claim-all pass (dry-run = check only).
        let outcomes = {
            let mut guard = store.lock().unwrap();
            claim_all(&mut guard, args.force, args.dry_run)
        };
        print_outcomes(&outcomes);
        std::process::exit(outcomes_exit_code(&outcomes));
    }

    menu(&store, &args);
}

fn menu(store: &Arc<Mutex<Store>>, args: &Args) {
    let watch_on = Arc::new(Mutex::new(false));
    println!("Ncell daily free 100MB claim{}", if args.dry_run { " (dry run)" } else { "" });
    println!("{ONE_SESSION_WARNING}");
    loop {
        {
            let guard = store.lock().unwrap();
            for line in status_lines(&guard) {
                println!("{line}");
            }
        }
        let watching = *watch_on.lock().unwrap();
        println!(
            "\n1) Check active account   2) Claim active account   3) Claim all\n\
             4) Switch account         5) Add / re-login account (OTP)\n\
             6) History                7) Watch {} (auto-claim every 30 min)\n\
             8) Log out active (delete tokens)   9) Remove active account\n\
             10) Logout all / delete all saved data   0) Quit",
            if watching { "OFF" } else { "ON" }
        );
        match prompt("> ").as_str() {
            "1" => {
                let mut guard = store.lock().unwrap();
                match guard.active_index() {
                    Some(idx) => match check_account(&mut guard, idx) {
                        Ok(Some((_, description))) => println!("Pack available: {description}"),
                        Ok(None) => println!(
                            "Free 100MB pack is not in the catalog yet (it usually appears later in the day)."
                        ),
                        Err(e) => println!("{e}"),
                    },
                    None => println!("No account yet. Log in with OTP (option 5)."),
                }
            }
            "2" => {
                if args.dry_run {
                    println!("Dry run: claiming is disabled. Use Check, or restart without --dry-run.");
                    continue;
                }
                let mut guard = store.lock().unwrap();
                match guard.active_index() {
                    Some(idx) => {
                        let outcome = claim_account(&mut guard, idx, args.force, false);
                        println!("{}", outcome.display_line());
                    }
                    None => println!("No account yet. Log in with OTP (option 5)."),
                }
            }
            "3" => {
                if store.lock().unwrap().accounts.is_empty() {
                    println!("No accounts yet. Log in with OTP (option 5).");
                    continue;
                }
                let outcomes = {
                    let mut guard = store.lock().unwrap();
                    claim_all(&mut guard, args.force, args.dry_run)
                };
                print_outcomes(&outcomes);
            }
            "4" => {
                let mut guard = store.lock().unwrap();
                if guard.accounts.is_empty() {
                    println!("No accounts yet.");
                    continue;
                }
                for (i, account) in guard.accounts.iter().enumerate() {
                    println!("{}) {}", i + 1, account.display_name());
                }
                let choice = prompt("Account number: ");
                match choice.parse::<usize>() {
                    Ok(n) if n >= 1 && n <= guard.accounts.len() => {
                        guard.active_msisdn = guard.accounts[n - 1].msisdn.clone();
                        match guard.save() {
                            Ok(()) => println!(
                                "Active account: {}",
                                guard.accounts[n - 1].display_name()
                            ),
                            Err(e) => println!("{e}"),
                        }
                    }
                    _ => println!("Invalid choice."),
                }
            }
            "5" => {
                let mut guard = store.lock().unwrap();
                if let Err(e) = login_flow(&mut guard) {
                    println!("{e}");
                }
            }
            "6" => {
                let guard = store.lock().unwrap();
                let history = guard.read_history(50);
                if history.is_empty() {
                    println!("No claim history yet.");
                }
                for line in history {
                    println!("{line}");
                }
            }
            "7" => {
                let mut flag = watch_on.lock().unwrap();
                *flag = !*flag;
                if *flag {
                    println!(
                        "Watch on: checking every {} min until claimed today (only while this program runs).",
                        watch_interval_secs() / 60
                    );
                    let store = Arc::clone(store);
                    let watch_on = Arc::clone(&watch_on);
                    let (force, dry_run) = (args.force, args.dry_run);
                    std::thread::spawn(move || {
                        // First cycle shortly after enabling, then per interval.
                        let mut wait = 2u64;
                        loop {
                            std::thread::sleep(Duration::from_secs(1));
                            if !*watch_on.lock().unwrap() {
                                return;
                            }
                            if wait > 0 {
                                wait -= 1;
                                continue;
                            }
                            let outcomes = {
                                let mut guard = store.lock().unwrap();
                                if guard.accounts.iter().all(|a| !a.logged_in()) {
                                    *watch_on.lock().unwrap() = false;
                                    println!("Watch: no saved login. Watch stopped.");
                                    return;
                                }
                                claim_all(&mut guard, force, dry_run)
                            };
                            print_outcomes(&outcomes);
                            let done = {
                                let guard = store.lock().unwrap();
                                !dry_run && all_claimed_today(&guard)
                            };
                            if done {
                                *watch_on.lock().unwrap() = false;
                                println!("Watch: all accounts claimed today. Watch stopped.");
                                return;
                            }
                            wait = watch_interval_secs();
                        }
                    });
                } else {
                    println!("Watch off.");
                }
            }
            "8" => {
                let mut guard = store.lock().unwrap();
                match guard.active_index() {
                    Some(idx) => {
                        let name = guard.accounts[idx].display_name();
                        match logout(&mut guard, idx) {
                            Ok(()) => println!(
                                "Logged out {name}: saved tokens deleted. The number stays \
                                 saved; option 9 removes it entirely."
                            ),
                            Err(e) => println!("{e}"),
                        }
                    }
                    None => println!("No active account."),
                }
            }
            "9" => {
                let mut guard = store.lock().unwrap();
                match guard.active_index() {
                    Some(idx) => {
                        let name = guard.accounts[idx].display_name();
                        println!(
                            "Remove {name}? Number, label, tokens and claimed-today \
                             record are deleted. Claim history is kept."
                        );
                        if prompt("Type y to remove: ").eq_ignore_ascii_case("y") {
                            match guard.remove_account(idx) {
                                Ok(removed) => println!(
                                    "Removed account {}.",
                                    mask_msisdn(&removed.msisdn)
                                ),
                                Err(e) => println!("{e}"),
                            }
                        } else {
                            println!("Cancelled.");
                        }
                    }
                    None => println!("No active account."),
                }
            }
            "10" => {
                let mut guard = store.lock().unwrap();
                if guard.accounts.is_empty() {
                    println!("No saved accounts or tokens to delete.");
                    continue;
                }
                println!(
                    "Logout all: {} saved account(s), all tokens and the state file \
                     are deleted. App settings are kept.",
                    guard.accounts.len()
                );
                if !prompt("Type DELETE to confirm: ").eq_ignore_ascii_case("delete") {
                    println!("Cancelled.");
                    continue;
                }
                let clear_history = prompt("Also delete claim history? (y/N): ")
                    .eq_ignore_ascii_case("y");
                match guard.delete_all_saved_data(clear_history) {
                    Ok(count) => {
                        *watch_on.lock().unwrap() = false;
                        println!(
                            "Logged out everywhere: {count} account(s) and all saved \
                             tokens deleted{}.",
                            if clear_history {
                                ", claim history deleted"
                            } else {
                                " (claim history kept)"
                            }
                        );
                    }
                    Err(e) => println!("{e}"),
                }
            }
            "0" | "q" | "quit" | "exit" => return,
            "" => continue,
            _ => println!("Invalid choice."),
        }
        println!();
    }
}
