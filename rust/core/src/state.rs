//! Local state: multi-account tokens + claimed-today records, claim
//! history log, and the cross-process file lock.
//!
//! State file (JSON, mode 0600 on Unix, atomic replace):
//! `{"accounts":[{label,msisdn,deviceId,accessToken,refreshToken,
//! expiresAtMs,lastClaimDate,lastClaimCode}], "activeMsisdn": "..."}`
//! The legacy single-account shape written by the Python script is read
//! and migrated on first save. Override the path with `NCELL_CLAIM_STATE`.
//! Never commit or share the state file: it holds live session tokens.
//!
//! History: append-only JSON lines next to the state file
//! (`claim-history.jsonl`): Nepal date/time, masked number, result, pack
//! name. No tokens, no OTPs.

use crate::{mask_msisdn, nepal_datetime_now, nepal_today, now_unix_ms, ClaimError, Result, Value};
use serde_json::json;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Account {
    pub label: String,
    pub msisdn: String,
    pub device_id: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_ms: i64,
    pub last_claim_date: String,
    pub last_claim_code: String,
}

impl Account {
    pub fn logged_in(&self) -> bool {
        !self.msisdn.is_empty() && !self.access_token.is_empty()
    }
    pub fn claimed_today(&self) -> bool {
        self.last_claim_date == nepal_today()
    }
    pub fn is_expired(&self) -> bool {
        self.expires_at_ms != 0 && now_unix_ms() + 30_000 >= self.expires_at_ms
    }
    pub fn display_name(&self) -> String {
        if self.label.is_empty() {
            mask_msisdn(&self.msisdn)
        } else {
            format!("{} ({})", self.label, mask_msisdn(&self.msisdn))
        }
    }
    fn to_json(&self) -> Value {
        json!({
            "label": self.label,
            "msisdn": self.msisdn,
            "deviceId": self.device_id,
            "accessToken": self.access_token,
            "refreshToken": self.refresh_token,
            "expiresAtMs": self.expires_at_ms,
            "lastClaimDate": self.last_claim_date,
            "lastClaimCode": self.last_claim_code,
        })
    }
    fn from_json(data: &Value) -> Account {
        let s = |k: &str| {
            data.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        Account {
            label: s("label"),
            msisdn: s("msisdn"),
            device_id: s("deviceId"),
            access_token: s("accessToken"),
            refresh_token: s("refreshToken"),
            expires_at_ms: crate::to_int_like(data.get("expiresAtMs")),
            last_claim_date: s("lastClaimDate"),
            last_claim_code: s("lastClaimCode"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    pub accounts: Vec<Account>,
    pub active_msisdn: String,
    pub path: PathBuf,
}

pub fn default_state_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("NCELL_CLAIM_STATE") {
        if !override_path.trim().is_empty() {
            return expand_home(&override_path);
        }
    }
    #[cfg(windows)]
    {
        let base = match std::env::var("APPDATA") {
            Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
            _ => home_dir().join("AppData").join("Roaming"),
        };
        return base.join("ncell-free-100mb").join("state.json");
    }
    #[cfg(target_os = "macos")]
    {
        return home_dir()
            .join("Library")
            .join("Application Support")
            .join("ncell-free-100mb")
            .join("state.json");
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let base = match std::env::var("XDG_STATE_HOME") {
            Ok(v) if !v.trim().is_empty() => expand_home(&v),
            _ => home_dir().join(".local").join("state"),
        };
        base.join("ncell-free-100mb").join("state.json")
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        home_dir().join(rest)
    } else if path == "~" {
        home_dir()
    } else {
        PathBuf::from(path)
    }
}

impl Store {
    pub fn load(path: PathBuf) -> Result<Store> {
        if !path.exists() {
            return Ok(Store { accounts: Vec::new(), active_msisdn: String::new(), path });
        }
        let text = std::fs::read_to_string(&path).map_err(|e| {
            ClaimError::msg(format!("State file is unreadable ({}): {e}", path.display()))
        })?;
        let data: Value = serde_json::from_str(&text).map_err(|e| {
            ClaimError::msg(format!("State file is unreadable ({}): {e}", path.display()))
        })?;
        if !data.is_object() {
            return Err(ClaimError::msg(format!(
                "State file is not a JSON object: {}",
                path.display()
            )));
        }
        let mut accounts = Vec::new();
        let mut active_msisdn = String::new();
        if let Some(list) = data.get("accounts").and_then(|v| v.as_array()) {
            for entry in list {
                if entry.is_object() {
                    let account = Account::from_json(entry);
                    if !account.msisdn.is_empty() {
                        accounts.push(account);
                    }
                }
            }
            active_msisdn = data
                .get("activeMsisdn")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        } else if data.get("msisdn").is_some() {
            // Legacy single-account shape (Python script): migrate.
            let account = Account::from_json(&data);
            if !account.msisdn.is_empty() {
                active_msisdn = account.msisdn.clone();
                accounts.push(account);
            }
        }
        if !accounts.iter().any(|a| a.msisdn == active_msisdn) {
            active_msisdn = accounts.first().map(|a| a.msisdn.clone()).unwrap_or_default();
        }
        Ok(Store { accounts, active_msisdn, path })
    }

    pub fn save(&self) -> Result<()> {
        let payload = json!({
            "accounts": self.accounts.iter().map(|a| a.to_json()).collect::<Vec<_>>(),
            "activeMsisdn": self.active_msisdn,
        });
        write_private_atomic(&self.path, &format!("{payload}\n"))
    }

    pub fn active_index(&self) -> Option<usize> {
        self.accounts.iter().position(|a| a.msisdn == self.active_msisdn)
    }

    pub fn index_of(&self, msisdn: &str) -> Option<usize> {
        self.accounts.iter().position(|a| a.msisdn == msisdn)
    }

    /// Insert or replace the account with the same msisdn; returns its index.
    pub fn upsert(&mut self, account: Account) -> usize {
        if let Some(idx) = self.index_of(&account.msisdn) {
            self.accounts[idx] = account;
            idx
        } else {
            self.accounts.push(account);
            self.accounts.len() - 1
        }
    }

    /// Log one account out: delete its saved tokens and device id.
    /// The account entry itself (number, label, claimed-today record)
    /// stays, so a re-login cannot double-claim by accident and the
    /// number does not have to be re-typed. Use `remove_account` to
    /// forget the number entirely.
    pub fn logout_account(&mut self, idx: usize) -> Result<()> {
        let account = &mut self.accounts[idx];
        account.access_token.clear();
        account.refresh_token.clear();
        account.device_id.clear();
        account.expires_at_ms = 0;
        self.save()
    }

    /// Remove an account entirely: number, label, tokens and the
    /// claimed-today record. If it was active, the next remaining
    /// account (or none) becomes active. Returns the removed account.
    pub fn remove_account(&mut self, idx: usize) -> Result<Account> {
        let removed = self.accounts.remove(idx);
        if self.active_msisdn == removed.msisdn {
            self.active_msisdn = self
                .accounts
                .get(idx)
                .or_else(|| self.accounts.first())
                .map(|a| a.msisdn.clone())
                .unwrap_or_default();
        }
        self.save()?;
        Ok(removed)
    }

    /// Log out everywhere and delete all saved account data: every
    /// account and token in memory, plus the state file itself (and
    /// the stale `gui-instance.json` left by the old local-web GUI,
    /// which held a session token). Claim history is deleted only
    /// when `clear_history` is true; app settings (language, close
    /// behaviour) are not account data and are kept. Returns how
    /// many accounts were deleted.
    pub fn delete_all_saved_data(&mut self, clear_history: bool) -> Result<usize> {
        let count = self.accounts.len();
        self.accounts.clear();
        self.active_msisdn.clear();
        let remove = |path: &Path| -> Result<()> {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(ClaimError::msg(format!(
                    "Cannot delete {}: {e}",
                    path.display()
                ))),
            }
        };
        remove(&self.path)?;
        if let Some(parent) = self.path.parent() {
            remove(&parent.join("gui-instance.json"))?;
        }
        if clear_history {
            remove(&self.history_path())?;
        }
        Ok(count)
    }

    pub fn history_path(&self) -> PathBuf {
        self.path
            .parent()
            .map(|p| p.join("claim-history.jsonl"))
            .unwrap_or_else(|| PathBuf::from("claim-history.jsonl"))
    }

    /// Append one history line. Best-effort: a history failure must never
    /// fail a claim that already succeeded.
    pub fn append_history(&self, msisdn: &str, result: &str, pack_name: &str) {
        let line = json!({
            "time": nepal_datetime_now(),
            "number": mask_msisdn(msisdn),
            "result": result,
            "pack": pack_name,
        })
        .to_string();
        let path = self.history_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) = options.open(&path) {
            let _ = writeln!(file, "{line}");
            let _ = file.sync_all();
        }
    }

    /// Most recent history entries, newest last, as display lines.
    pub fn read_history(&self, limit: usize) -> Vec<String> {
        let Ok(text) = std::fs::read_to_string(self.history_path()) else {
            return Vec::new();
        };
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let start = lines.len().saturating_sub(limit);
        lines[start..]
            .iter()
            .map(|line| match serde_json::from_str::<Value>(line) {
                Ok(entry) => {
                    let get = |k: &str| entry.get(k).and_then(|v| v.as_str()).unwrap_or("");
                    let pack = get("pack");
                    if pack.is_empty() {
                        format!("{}  {}  {}", get("time"), get("number"), get("result"))
                    } else {
                        format!("{}  {}  {}  {}", get("time"), get("number"), get("result"), pack)
                    }
                }
                Err(_) => line.to_string(),
            })
            .collect()
    }
}

/// Write `contents` to `path` atomically (temp file + rename), mode 0600
/// and parent dir 0700 on Unix. On Windows the file inherits the user
/// profile ACLs of %APPDATA%.
pub fn write_private_atomic(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ClaimError::msg(format!("Cannot create {}: {e}", parent.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let tmp = parent.join(format!(".state-{}.tmp", crate::random_hex(6)));
    let write_result = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(ClaimError::msg(format!(
            "Cannot save state file {}: {e}",
            path.display()
        )));
    }
    Ok(())
}

/// One process at a time: parallel runs would race refresh-token rotation.
/// Non-blocking; the loser gets a clean error instead of waiting.
pub struct FileLock {
    #[allow(dead_code)]
    file: File,
}

impl FileLock {
    pub fn acquire(state_path: &Path) -> Result<FileLock> {
        let mut lock_path = state_path.to_path_buf();
        let name = format!(
            "{}.lock",
            state_path.file_name().and_then(|n| n.to_str()).unwrap_or("state.json")
        );
        lock_path.set_file_name(name);
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                ClaimError::msg(format!("Cannot create {}: {e}", parent.display()))
            })?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| ClaimError::msg(format!("Cannot open lock file: {e}")))?;
        if !try_lock_exclusive(&file) {
            return Err(ClaimError::msg(
                "Another claim run is already in progress (GUI or TUI). Close it first.",
            ));
        }
        Ok(FileLock { file })
    }
}

#[cfg(unix)]
fn try_lock_exclusive(file: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 }
}

#[cfg(windows)]
fn try_lock_exclusive(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        event: *mut std::ffi::c_void,
    }
    extern "system" {
        fn LockFileEx(
            file: *mut std::ffi::c_void,
            flags: u32,
            reserved: u32,
            bytes_low: u32,
            bytes_high: u32,
            overlapped: *mut Overlapped,
        ) -> i32;
    }
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x2;
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x1;
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        event: std::ptr::null_mut(),
    };
    unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        ) != 0
    }
}

#[cfg(not(any(unix, windows)))]
fn try_lock_exclusive(_file: &File) -> bool {
    true // no locking available on this platform
}
