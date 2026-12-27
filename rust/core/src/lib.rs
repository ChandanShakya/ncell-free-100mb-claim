//! Shared core for the claim-only Ncell daily free 100MB tool.
//!
//! Faithful Rust port of `ncell-free-100mb-claim.py` (itself a port of the
//! claim flow in the ncell-lite fork), plus multi-account state, claim
//! history and desktop notifications. Claim-only: no balance, no pack
//! browsing, nothing else.
//!
//! WARNING: Ncell allows ONE session per number (verified 2026-12-27) --
//! logging in here logs the phone app out, and logging back into the app
//! kills these tokens. Pick one: this tool OR the app, not both.

pub mod client;
pub mod matcher;
pub mod state;

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

pub use serde_json::Value;

pub const BASE_URL: &str = "https://sca.ncell.com.np/adl/et/telco/selfcare/ncell/api";
pub const APP_VERSION: &str = "8.4.0.0";
pub const ONE_SESSION_WARNING: &str =
    "Warning: Ncell allows one session per number; this login will log your phone app out.";

/// Watch re-check interval: 30 minutes. `NCELL_CLAIM_WATCH_SECS` overrides
/// it (mainly for testing); values below 5s are ignored.
pub fn watch_interval_secs() -> u64 {
    std::env::var("NCELL_CLAIM_WATCH_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v >= 5)
        .unwrap_or(30 * 60)
}

#[derive(Debug, Clone)]
pub enum ClaimError {
    /// Generic error, exit code 1.
    Message(String),
    /// No usable login; OTP login needed. Exit code 3.
    LoginNeeded(String),
    /// Pack not in catalog, or ambiguous tie. Exit code 2.
    PackNotFound(String),
    /// Network failure; outcome of a subscribe may be unknown. Exit 1.
    Network(String),
    /// Ncell API error with HTTP status and response code. Exit 1.
    Api { status: u16, code: String, desc: String },
}

impl ClaimError {
    pub fn msg(s: impl Into<String>) -> Self {
        ClaimError::Message(s.into())
    }
    pub fn exit_code(&self) -> i32 {
        match self {
            ClaimError::LoginNeeded(_) => 3,
            ClaimError::PackNotFound(_) => 2,
            _ => 1,
        }
    }
    pub fn api_code(&self) -> Option<&str> {
        match self {
            ClaimError::Api { code, .. } => Some(code),
            _ => None,
        }
    }
    pub fn api_status(&self) -> Option<u16> {
        match self {
            ClaimError::Api { status, .. } => Some(*status),
            _ => None,
        }
    }
}

impl fmt::Display for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClaimError::Message(s)
            | ClaimError::LoginNeeded(s)
            | ClaimError::PackNotFound(s)
            | ClaimError::Network(s) => write!(f, "{s}"),
            ClaimError::Api { status, code, desc } => {
                write!(f, "Ncell API error: HTTP {status}, code {code}")?;
                if !desc.is_empty() && desc != code {
                    write!(f, " ({desc})")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ClaimError {}

pub type Result<T> = std::result::Result<T, ClaimError>;

// ---------------------------------------------------------------------------
// Small JSON helpers (port of the app's JsonExt.str and the Python helpers)
// ---------------------------------------------------------------------------

/// String field of a JSON object: trimmed, `"null"` (any case) reads as "".
pub fn str_field(obj: Option<&Value>, key: &str) -> String {
    let Some(obj) = obj else { return String::new() };
    let Some(value) = obj.get(key) else { return String::new() };
    let text = match value {
        Value::Null => return String::new(),
        Value::String(s) => s.trim().to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string().trim().to_string(),
    };
    if text.eq_ignore_ascii_case("null") {
        String::new()
    } else {
        text
    }
}

pub fn to_float(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    let number = match value {
        Value::Bool(_) | Value::Null => return None,
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if number.is_finite() {
        Some(number)
    } else {
        None
    }
}

pub fn to_int_like(value: Option<&Value>) -> i64 {
    to_float(value).map(|n| n as i64).unwrap_or(0)
}

pub fn parse_long_id(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Bool(_) => None,
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn normalize_msisdn(raw: &str) -> Result<String> {
    let mut clean: String = raw.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if let Some(rest) = clean.strip_prefix("+977") {
        clean = rest.to_string();
    } else if clean.starts_with("977") && clean.len() == 13 {
        clean = clean[3..].to_string();
    }
    if clean.len() != 10 || !clean.starts_with('9') || !clean.chars().all(|c| c.is_ascii_digit()) {
        return Err(ClaimError::msg("Enter a valid 10-digit Ncell mobile number"));
    }
    Ok(clean)
}

pub fn mask_msisdn(msisdn: &str) -> String {
    if msisdn.len() == 10 {
        format!("{}******{}", &msisdn[..2], &msisdn[8..])
    } else {
        "***".to_string()
    }
}

// ---------------------------------------------------------------------------
// Time (no chrono: civil-date arithmetic on Unix seconds)
// ---------------------------------------------------------------------------

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// (year, month, day, hour, minute, second) in UTC for a Unix timestamp.
pub fn utc_parts(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let secs = unix_secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d, (secs / 3600) as u32, ((secs % 3600) / 60) as u32, (secs % 60) as u32)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Nepal is fixed UTC+05:45 (no DST).
pub const NEPAL_OFFSET_SECS: i64 = 5 * 3600 + 45 * 60;

pub fn nepal_date_at(unix_secs: i64) -> String {
    let (y, m, d, ..) = utc_parts(unix_secs + NEPAL_OFFSET_SECS);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn nepal_today() -> String {
    nepal_date_at(now_unix_ms() / 1000)
}

/// "YYYY-MM-DD HH:MM:SS" in Nepal time, for the claim history log.
pub fn nepal_datetime_now() -> String {
    let (y, mo, d, h, mi, s) = utc_parts(now_unix_ms() / 1000 + NEPAL_OFFSET_SECS);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// ISO-8601 UTC timestamp with milliseconds, as the app sends it.
pub fn iso_timestamp_now() -> String {
    let ms = now_unix_ms();
    let (y, mo, d, h, mi, s) = utc_parts(ms.div_euclid(1000));
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{:03}Z", ms.rem_euclid(1000))
}

/// Parse the token `expiresIn` field: seconds-from-now, or an ISO datetime.
pub fn parse_expiry_ms(raw: Option<&Value>) -> i64 {
    let Some(raw) = raw else { return 0 };
    if matches!(raw, Value::Bool(_)) {
        return 0;
    }
    if let Some(number) = to_float(Some(raw)) {
        if number > 0.0 {
            return now_unix_ms() + (number * 1000.0) as i64;
        }
    }
    let text = match raw {
        Value::String(s) => s.trim().to_string(),
        _ => return 0,
    };
    // %Y-%m-%dT%H:%M:%S(.%f)Z or %Y-%m-%d %H:%M:%S, treated as UTC.
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return 0;
    }
    let num = |a: usize, b: usize| text.get(a..b).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(s)) = (
        num(0, 4),
        num(5, 7),
        num(8, 10),
        num(11, 13),
        num(14, 16),
        num(17, 19),
    ) else {
        return 0;
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return 0;
    }
    (days_from_civil(y, mo as u32, d as u32) * 86_400 + h * 3600 + mi * 60 + s) * 1000
}

// ---------------------------------------------------------------------------
// Randomness (device id, request id, GUI token) without a rand crate
// ---------------------------------------------------------------------------

pub fn random_bytes(buf: &mut [u8]) {
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            if f.read_exact(buf).is_ok() {
                return;
            }
        }
    }
    #[cfg(windows)]
    {
        // BCryptGenRandom with BCRYPT_USE_SYSTEM_PREFERRED_RNG (0x2).
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                alg: *mut std::ffi::c_void,
                buf: *mut u8,
                len: u32,
                flags: u32,
            ) -> i32;
        }
        let status = unsafe {
            BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, 0x2)
        };
        if status == 0 {
            return;
        }
    }
    // Last-resort fallback (should not happen on supported platforms):
    // xorshift seeded from time + pid. Not cryptographic.
    let mut seed = (now_unix_ms() as u64) ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15;
    for byte in buf.iter_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        *byte = (seed >> 32) as u8;
    }
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    random_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// UUIDv4-shaped request id, like the app/Python `uuid.uuid4()`.
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    random_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

// ---------------------------------------------------------------------------
// Desktop notifications: best-effort, degrade silently.
// Linux notify-send, macOS osascript, Windows PowerShell toast with a
// msg/balloon fallback. Disable with NCELL_CLAIM_NO_NOTIFY=1.
// ---------------------------------------------------------------------------

pub fn notify(title: &str, body: &str) {
    if std::env::var_os("NCELL_CLAIM_NO_NOTIFY").is_some() {
        return;
    }
    use std::process::{Command, Stdio};
    let spawn = |mut cmd: Command| {
        let _ = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    };
    #[cfg(target_os = "linux")]
    spawn({
        let mut c = Command::new("notify-send");
        c.arg(title).arg(body);
        c
    });
    #[cfg(target_os = "macos")]
    spawn({
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut c = Command::new("osascript");
        c.arg("-e").arg(format!(
            "display notification \"{}\" with title \"{}\"",
            esc(body),
            esc(title)
        ));
        c
    });
    #[cfg(windows)]
    spawn({
        let esc = |s: &str| s.replace('\'', "''");
        let script = format!(
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
             $t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
             $x = $t.GetElementsByTagName('text'); \
             $x.Item(0).AppendChild($t.CreateTextNode('{}')) | Out-Null; \
             $x.Item(1).AppendChild($t.CreateTextNode('{}')) | Out-Null; \
             [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Ncell Free 100MB').Show([Windows.UI.Notifications.ToastNotification]::new($t))",
            esc(title),
            esc(body)
        );
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
        c
    });
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (title, body);
    }
}

// ---------------------------------------------------------------------------
// Offline self-test (port of FreeDailyPackChecks.kt / the Python self-test,
// plus the structured-validity and conflicting-amount fixture rules).
// Returns the number of checks passed; Err lists failed check indexes.
// ---------------------------------------------------------------------------

pub fn self_test() -> std::result::Result<usize, Vec<usize>> {
    use matcher::{find_free_pack, free_pack_score};
    use serde_json::json;

    fn pack(
        code: &str,
        price: Option<Value>,
        validity: Value,
        uom: &str,
        data_mb: Option<&str>,
        name: &str,
        category: &str,
        description: &str,
    ) -> Value {
        let mut pkg = json!({
            "ncellName": name,
            "categoryName": category,
            "displayInfo": {"displayName": name, "description": description},
            "techInfo": {"subscriptionCode": code, "validity": validity, "validityUom": uom},
        });
        if let Some(price) = price {
            pkg["productOfferingPrice"] = json!({"price": price});
        }
        if let Some(data_mb) = data_mb {
            pkg["accounts"] = json!([{"accountType": "DATA", "amount": data_mb, "amountUom": "MB"}]);
        }
        pkg
    }
    fn base(code: &str) -> Value {
        pack(code, Some(json!("0")), json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA & VOICE", "")
    }
    fn plans(packs: Vec<Value>) -> Value {
        json!({"availablePackages": packs})
    }

    let tie = find_free_pack(&plans(vec![base("A100"), base("B100")]));
    let single = find_free_pack(&plans(vec![base("A100")]));
    let mut checks: Vec<bool> = vec![
        find_free_pack(&plans(vec![base("FREE100")])).pack.is_some(),
        free_pack_score(&pack("FREE100", Some(json!(0)), json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA", "")).is_some(),
        find_free_pack(&plans(vec![pack("NOPRICE", None, json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA", "")])).pack.is_none(),
        find_free_pack(&plans(vec![pack("BLANK", Some(json!("")), json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA", "")])).pack.is_none(),
        find_free_pack(&plans(vec![pack("PAID", Some(json!("10")), json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA", "")])).pack.is_none(),
        find_free_pack(&plans(vec![pack("WEEK", Some(json!("0")), json!("7"), "DAY", Some("100"), "Daily Free 100MB", "DATA", "")])).pack.is_none(),
        find_free_pack(&plans(vec![pack("BIG", Some(json!("0")), json!("1"), "DAY", Some("200"), "Daily Free 100MB", "DATA", "")])).pack.is_none(),
        find_free_pack(&plans(vec![base("")])).pack.is_none(),
        find_free_pack(&json!({"bestOffers": [pack(
            "BEST100", Some(json!("0.00")), json!("1 DAY"), "", None,
            "Daily Free Data", "Best Offer", "Get 100MB free data for today",
        )]})).pack.is_some(),
        find_free_pack(&plans(vec![pack(
            "TEXT1000", Some(json!("0")), json!("1"), "DAY", None,
            "Daily Data", "DATA", "1000MB for a day",
        )])).pack.is_none(),
        find_free_pack(&json!({
            "availablePackages": [base("FREE100")],
            "bestOffers": [base("FREE100")],
        })).pack.is_some(),
        tie.pack.is_none() && tie.tied && tie.score == single.score,
        // Structured validity object {duration:24, unit:"hours"}.
        find_free_pack(&plans(vec![pack(
            "STRUCT24", Some(json!("0")), json!({"duration": 24, "unit": "hours"}), "", None,
            "Free Data", "DATA", "100MB",
        )])).pack.is_some(),
        // Conflicting MB amount in title/description rejects.
        find_free_pack(&plans(vec![pack(
            "CONFLICT", Some(json!("0")), json!("1"), "DAY", None,
            "Free 100MB Daily", "DATA", "50MB",
        )])).pack.is_none(),
    ];

    // Subscribe body: exact fields, price stays the catalog's "0".
    let account = state::Account {
        msisdn: "9800000000".to_string(),
        device_id: "0123456789abcdef".to_string(),
        ..Default::default()
    };
    let body = client::subscribe_body(&account, &base("FREE100")).expect("subscribe body");
    let summary = &body["productSubscriptionSummaryRequest"];
    checks.extend([
        summary["subscriptionCode"] == json!("FREE100"),
        summary["productPrice"] == json!("0"),
        summary["medium"] == json!("APP") && summary["linkId"] == json!("0000000000000000"),
        summary["termCode"] == json!(0) && summary["useCoupon"] == json!(false),
        body["requestHeader"]["action"] == json!("SUBSCRIBE"),
        body["requestHeader"]["appVersion"] == json!(APP_VERSION),
        client::subscribe_body(
            &account,
            &pack("PAID", Some(json!("10")), json!("1"), "DAY", Some("100"), "Daily Free 100MB", "DATA", ""),
        )
        .is_err(),
    ]);

    let failed: Vec<usize> = checks
        .iter()
        .enumerate()
        .filter(|(_, ok)| !**ok)
        .map(|(i, _)| i)
        .collect();
    if failed.is_empty() {
        Ok(checks.len())
    } else {
        Err(failed)
    }
}
