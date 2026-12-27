//! Ncell API client: request envelope, OTP login, token refresh with
//! rotation persisted immediately, catalog fetch (Best Offers + category
//! plans), subscribe, and the check/claim/claim-all flows shared by the
//! GUI and TUI. Port of the Python reference / ncell-lite claim flow.

use crate::matcher::{describe_pack, explicit_price, find_free_pack, pack_title, subscription_code};
use crate::state::{Account, Store};
use crate::{
    iso_timestamp_now, mask_msisdn, nepal_today, new_uuid, normalize_msisdn, notify,
    parse_expiry_ms, parse_long_id, random_hex, str_field, to_float, to_int_like, ClaimError,
    Result, Value, APP_VERSION, BASE_URL,
};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;

const ACCESS_EXPIRED_CODES: [&str; 3] = ["LGN2001", "LGN2002", "IMG5001"];
const SESSION_DEAD_CODES: [&str; 2] = ["LGN2004", "CAU2008"];

/// API base URL. `NCELL_CLAIM_BASE_URL` overrides it for offline mock
/// testing only (shared/mock-server); never point it at a server you
/// do not control, because OTPs and tokens go wherever it says.
pub fn base_url() -> String {
    base_url_from(std::env::var("NCELL_CLAIM_BASE_URL").ok())
}

fn base_url_from(override_url: Option<String>) -> String {
    match override_url {
        Some(url) if !url.trim().is_empty() => url.trim().trim_end_matches('/').to_string(),
        _ => BASE_URL.to_string(),
    }
}

fn device_model() -> String {
    std::env::var("NCELL_DEVICE_MODEL").unwrap_or_else(|_| "Android".to_string())
}

pub fn request_header(msisdn: &str, action: &str, device_id: &str) -> Value {
    let mut header = json!({
        "requestId": new_uuid(),
        "timestamp": iso_timestamp_now(),
        "channel": "sca",
        "deviceType": "android",
        "deviceModel": device_model(),
        "networkType": "WIFI",
        "clientip": "N/A",
        "action": action,
        "msisdn": msisdn,
        "location": "N/A",
        "primaryMsisdn": msisdn,
        "languageCode": "1",
        "appVersion": APP_VERSION,
    });
    if !device_id.is_empty() {
        header["deviceId"] = json!(device_id);
    }
    header
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(25))
            .redirects(0) // surface 3xx as an error, like the app
            .build()
    })
}

fn post_raw(path: &str, body: &Value, token: Option<&str>) -> Result<(u16, Value)> {
    let mut request = agent()
        .post(&format!("{}{path}", base_url()))
        .set("Accept", "application/json")
        .set("Content-Type", "application/json; charset=utf-8")
        .set("User-Agent", "ncell-free-100mb-claim/1.0");
    if let Some(token) = token {
        if !token.is_empty() {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
    }
    let (status, text) = match request.send_json(body.clone()) {
        Ok(response) => {
            let status = response.status();
            let text = response.into_string().map_err(|e| {
                ClaimError::Network(format!("Could not read Ncell response: {e}"))
            })?;
            (status, text)
        }
        Err(ureq::Error::Status(status, response)) => {
            let text = response.into_string().unwrap_or_default();
            (status, text)
        }
        Err(ureq::Error::Transport(transport)) => {
            let message = transport.to_string();
            if message.to_lowercase().contains("timed out") || message.to_lowercase().contains("timeout") {
                return Err(ClaimError::Network(
                    "Request timed out. Outcome unknown; check Active Packs before retrying."
                        .to_string(),
                ));
            }
            return Err(ClaimError::Network(format!(
                "Could not reach Ncell servers: {message}"
            )));
        }
    };
    if text.trim().is_empty() {
        if (200..=299).contains(&status) {
            return Ok((status, json!({})));
        }
        return Err(ClaimError::Api { status, code: format!("HTTP{status}"), desc: String::new() });
    }
    let parsed: Value = serde_json::from_str(&text).map_err(|_| ClaimError::Api {
        status,
        code: format!("HTTP{status}"),
        desc: String::new(),
    })?;
    match parsed {
        Value::Array(items) => Ok((status, json!({"items": items}))),
        Value::Object(_) => Ok((status, parsed)),
        _ => Err(ClaimError::Api { status, code: format!("HTTP{status}"), desc: String::new() }),
    }
}

pub fn build_api_error(status: u16, payload: &Value) -> ClaimError {
    let header = payload.get("responseHeader").filter(|v| v.is_object());
    let desc = header
        .and_then(|h| h.get("responseDescDisplay"))
        .map(|v| match v {
            Value::String(s) => s.trim().to_string(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let raw_code = header
        .and_then(|h| h.get("responseCode"))
        .map(|v| match v {
            Value::Null => String::new(),
            Value::String(s) => s.trim().to_string(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    // desc like "LGN2004" ([A-Z]{2,8}\d{4}) is the real code.
    let desc_is_code = {
        let split = desc.find(|c: char| c.is_ascii_digit());
        match split {
            Some(i) => {
                let (letters, digits) = desc.split_at(i);
                (2..=8).contains(&letters.len())
                    && letters.chars().all(|c| c.is_ascii_uppercase())
                    && digits.len() == 4
                    && digits.chars().all(|c| c.is_ascii_digit())
            }
            None => false,
        }
    };
    let code = if desc_is_code {
        desc.clone()
    } else if !raw_code.is_empty() && raw_code.len() <= 32 && raw_code.chars().all(|c| c.is_alphanumeric()) {
        raw_code
    } else {
        format!("HTTP{status}")
    };
    ClaimError::Api { status, code, desc }
}

/// Checked call: HTTP 2xx AND responseHeader.responseCode == "200".
fn post_checked(path: &str, body: &Value, token: Option<&str>) -> Result<Value> {
    let (status, payload) = post_raw(path, body, token)?;
    let code = payload
        .get("responseHeader")
        .and_then(|h| h.get("responseCode"))
        .map(|v| match v {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        })
        .unwrap_or(None);
    if !(200..=299).contains(&status) || code.as_deref() != Some("200") {
        return Err(build_api_error(status, &payload));
    }
    Ok(payload)
}

// ---------------------------------------------------------------------------
// Auth: OTP login + refresh with rotation persisted immediately
// ---------------------------------------------------------------------------

fn apply_tokens(store: &mut Store, idx: usize, payload: &Value) -> Result<()> {
    let body = ["validateOTPResponse", "refreshTokenResponse", "userAuthResponse"]
        .iter()
        .find_map(|key| payload.get(key).filter(|v| v.is_object()))
        .ok_or_else(|| ClaimError::msg("Login response had no token block; not saving anything"))?;
    let access = str_field(Some(body), "accessToken");
    if access.is_empty() {
        return Err(ClaimError::msg("Login response had no access token; not saving anything"));
    }
    let refresh = str_field(Some(body), "refreshToken");
    let expires = parse_expiry_ms(body.get("expiresIn"));
    let account = &mut store.accounts[idx];
    account.access_token = access;
    if !refresh.is_empty() {
        account.refresh_token = refresh;
    }
    account.expires_at_ms = expires;
    store.save() // persist rotation before any further call
}

/// A login in progress between OTP generate and validate.
#[derive(Debug, Clone)]
pub struct PendingLogin {
    pub msisdn: String,
    pub device_id: String,
    pub label: String,
}

/// Send an OTP. Reuses the saved device id for a known number.
/// Caller must show ONE_SESSION_WARNING before calling this.
pub fn send_otp(store: &Store, raw_msisdn: &str, label: &str) -> Result<PendingLogin> {
    let msisdn = normalize_msisdn(raw_msisdn)?;
    let device_id = store
        .index_of(&msisdn)
        .map(|idx| store.accounts[idx].device_id.clone())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| random_hex(8)); // 16 hex chars, like uuid4().hex[:16]
    let body = json!({
        "generateOTPRequest": {"msisdn": msisdn, "deviceId": device_id, "action": "LOGIN"},
        "requestHeader": request_header(&msisdn, "LOGIN", &device_id),
    });
    post_checked("/v1.0/user/otp/generate", &body, None)?;
    Ok(PendingLogin { msisdn, device_id, label: label.trim().to_string() })
}

/// Validate the OTP, save tokens, make the account active. Returns its index.
pub fn validate_otp(store: &mut Store, pending: &PendingLogin, otp: &str) -> Result<usize> {
    let otp = otp.trim();
    if !(4..=8).contains(&otp.len()) || !otp.chars().all(|c| c.is_ascii_digit()) {
        return Err(ClaimError::msg("Enter a valid 6-digit OTP"));
    }
    let body = json!({
        "validateOTPRequest": {
            "msisdn": pending.msisdn,
            "deviceId": pending.device_id,
            "otpDetail": {"action": "LOGIN", "otp": otp},
        },
        "requestHeader": request_header(&pending.msisdn, "LOGIN", &pending.device_id),
    });
    let payload = post_checked("/v1.0/user/otp/validate", &body, None)?;
    let existing = store.index_of(&pending.msisdn).map(|i| store.accounts[i].clone());
    let label = if !pending.label.is_empty() {
        pending.label.clone()
    } else {
        existing.as_ref().map(|a| a.label.clone()).unwrap_or_default()
    };
    let account = Account {
        label,
        msisdn: pending.msisdn.clone(),
        device_id: pending.device_id.clone(),
        // Fresh login clears the claimed-today record (Python parity).
        last_claim_date: String::new(),
        last_claim_code: String::new(),
        ..Default::default()
    };
    let idx = store.upsert(account);
    store.active_msisdn = pending.msisdn.clone();
    apply_tokens(store, idx, &payload)?;
    Ok(idx)
}

pub fn refresh(store: &mut Store, idx: usize) -> Result<()> {
    let account = &store.accounts[idx];
    if account.refresh_token.is_empty() {
        return Err(ClaimError::LoginNeeded(
            "Session expired and no refresh token saved. Log in again with OTP.".to_string(),
        ));
    }
    let body = json!({
        "refreshTokenRequest": {"refreshToken": account.refresh_token},
        // The app really sends LOGOUT_ACTION here; keep parity with the fork.
        "requestHeader": request_header(&account.msisdn, "LOGOUT_ACTION", &account.device_id),
    });
    let payload = post_checked("/v1.0/user/refresh/token", &body, None).map_err(|err| {
        let dead = err.api_code().map(|c| SESSION_DEAD_CODES.contains(&c)).unwrap_or(false);
        let expired_401 = err.api_status() == Some(401)
            && err.api_code().map(|c| ACCESS_EXPIRED_CODES.contains(&c)).unwrap_or(false);
        if dead || expired_401 {
            ClaimError::LoginNeeded(
                "Session is dead. Log in again with a fresh OTP.".to_string(),
            )
        } else {
            err
        }
    })?;
    apply_tokens(store, idx, &payload)
}

/// Run `f` with the account; refresh once and retry once on an
/// expired-token 401. Session-dead codes become LoginNeeded.
/// Never use this around subscribe: subscribe is never auto-retried.
fn authenticated<T>(
    store: &mut Store,
    idx: usize,
    mut f: impl FnMut(&Account) -> Result<T>,
) -> Result<T> {
    if store.accounts[idx].is_expired() {
        refresh(store, idx)?;
    }
    match f(&store.accounts[idx]) {
        Ok(value) => Ok(value),
        Err(err) => {
            if err.api_code().map(|c| SESSION_DEAD_CODES.contains(&c)).unwrap_or(false) {
                return Err(ClaimError::LoginNeeded(
                    "Session is dead. Log in again with a fresh OTP.".to_string(),
                ));
            }
            let needs_refresh = err.api_status() == Some(401)
                && err
                    .api_code()
                    .map(|c| ACCESS_EXPIRED_CODES.contains(&c) || c == "HTTP401")
                    .unwrap_or(false);
            if !needs_refresh {
                return Err(err);
            }
            refresh(store, idx)?;
            match f(&store.accounts[idx]) {
                Ok(value) => Ok(value),
                Err(err2) => {
                    if err2.api_code().map(|c| SESSION_DEAD_CODES.contains(&c)).unwrap_or(false) {
                        Err(ClaimError::LoginNeeded(
                            "Session is dead. Log in again with a fresh OTP.".to_string(),
                        ))
                    } else {
                        Err(err2)
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Catalog fetch (port of AccountApi.fetchAllPlans + normalizeBestOffer)
// ---------------------------------------------------------------------------

fn best_offers(account: &Account) -> Result<Vec<Value>> {
    let body = json!({
        "queryCampingDto": {
            "campaignStatus": "",
            "campaignType": "NA",
            "channel": "sca",
            "msisdn": account.msisdn,
            "sortCriteria": "price",
            "isDescending": false,
        },
        "requestHeader": request_header(&account.msisdn, "CAMPAIGN", &account.device_id),
    });
    let payload = post_checked(
        "/v1.0/campaignmgt/campaigns/query/v2",
        &body,
        Some(&account.access_token),
    )?;
    payload
        .get("subscriberEligibleCampaigns")
        .and_then(|v| v.as_array())
        .cloned()
        .ok_or_else(|| ClaimError::msg("Best Offers response had no subscriberEligibleCampaigns list"))
}

fn query_categories(account: &Account) -> Result<Vec<Value>> {
    let body = json!({
        "requestHeader": request_header(&account.msisdn, "SHOP", &account.device_id),
        "roaming": false,
    });
    let payload = post_checked("/v1.0/query/category", &body, Some(&account.access_token))?;
    payload
        .get("categoryList")
        .and_then(|v| v.as_array())
        .cloned()
        .ok_or_else(|| ClaimError::msg("Category response had no categoryList"))
}

fn category_plans(account: &Account, category_id: i64) -> Result<Vec<Value>> {
    let body = json!({
        "languageCode": "1",
        "keyword": "",
        "pageableDto": {"pageNumber": 0, "pageSize": 100},
        "sortby": {"name": "price", "isDescending": false},
        "categoryId": category_id,
        "msisdn": account.msisdn,
        "requestHeader": request_header(&account.msisdn, "SHOP", &account.device_id),
    });
    let payload = post_checked("/v1.0/product/category-plans", &body, Some(&account.access_token))?;
    Ok(payload
        .get("availablePackages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default())
}

pub fn normalize_best_offer(campaign: &Value, code_to_id: &HashMap<String, String>) -> Value {
    let params: Vec<&Value> = campaign
        .get("actions")
        .and_then(|a| a.get("params"))
        .and_then(|p| p.as_array())
        .map(|list| list.iter().filter(|p| p.is_object()).collect())
        .unwrap_or_default();
    let mut sub_code = String::new();
    for param in &params {
        if str_field(Some(param), "name") == "optin_store_r_id" {
            sub_code = str_field(Some(param), "value");
            break;
        }
    }
    if sub_code.is_empty() {
        if let Some(first) = params.first() {
            sub_code = str_field(Some(first), "value");
        }
    }
    if sub_code.is_empty() {
        sub_code = str_field(Some(campaign), "subscriptionCode");
    }
    let offer_id = code_to_id
        .get(&sub_code)
        .cloned()
        .unwrap_or_else(|| str_field(Some(campaign), "offerId"));
    let price = match campaign.get("price") {
        Some(Value::Number(n)) => format!("{:.2}", n.as_f64().unwrap_or(0.0)),
        Some(Value::Null) | None => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(other) => other.to_string(),
    };
    let mut validity = str_field(Some(campaign), "resourceValidity");
    if validity.is_empty() {
        validity = format!(
            "{} {}",
            str_field(Some(campaign), "validity"),
            str_field(Some(campaign), "validityUom")
        )
        .trim()
        .to_string();
    }
    let mut name = str_field(Some(campaign), "offerName");
    if name.is_empty() {
        name = str_field(Some(campaign), "campaignName");
    }
    let mut desc = str_field(Some(campaign), "description");
    if desc.is_empty() {
        desc = str_field(Some(campaign), "subscriberOfferMessage");
    }
    let mut normalized = json!({
        "id": offer_id,
        "ncellName": name,
        "categoryName": "Best Offer",
        "displayInfo": {"displayName": name, "description": desc, "offerName": "Best Offer"},
        "productOfferingPrice": {"price": price, "priceUom": "NPR"},
        "techInfo": {"subscriptionCode": sub_code, "validity": validity, "validityUom": ""},
    });
    let end_date = str_field(Some(campaign), "campaignEndDate");
    if !end_date.is_empty() {
        normalized["campaignEndDate"] = json!(end_date);
    }
    let daily_limit = to_int_like(campaign.get("dailyLimit"));
    if daily_limit > 0 {
        normalized["dailyLimit"] = json!(daily_limit);
    }
    normalized
}

pub fn fetch_all_plans(account: &Account) -> Result<Value> {
    let categories = query_categories(account)?;
    let mut targets: Vec<(i64, i64, String)> = Vec::new();
    let mut seen_cats: HashSet<i64> = HashSet::new();
    for cat in &categories {
        if !cat.is_object() {
            continue;
        }
        let name = str_field(Some(cat), "name");
        if !matches!(name.as_str(), "GSM_DATA" | "GSM_VOICE" | "GSM_SMS") {
            continue;
        }
        let Some(cat_id) = parse_long_id(cat.get("id")) else {
            continue;
        };
        if !seen_cats.insert(cat_id) {
            continue;
        }
        let mut display = str_field(Some(cat), "displayName");
        if display.is_empty() {
            display = name.clone();
        }
        let mut tag_id = cat_id;
        if let Some(tags) = cat.get("tags").and_then(|v| v.as_array()) {
            for tag in tags {
                if tag.is_object() && str_field(Some(tag), "name").eq_ignore_ascii_case("all packs") {
                    if let Some(parsed) = parse_long_id(tag.get("id")) {
                        tag_id = parsed;
                    }
                    break;
                }
            }
        }
        targets.push((cat_id, tag_id, display));
    }

    // The app also treats Best Offers as optional.
    let raw_best = best_offers(account).unwrap_or_default();

    let mut merged: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut code_to_id: HashMap<String, String> = HashMap::new();
    for (cat_id, tag_id, display) in &targets {
        for pkg in category_plans(account, *cat_id)? {
            if !pkg.is_object() {
                continue;
            }
            let id_str = str_field(Some(&pkg), "id");
            if !id_str.is_empty() && !seen_ids.insert(id_str.clone()) {
                continue;
            }
            let sub_code = str_field(pkg.get("techInfo"), "subscriptionCode");
            if !sub_code.is_empty() && !id_str.is_empty() {
                code_to_id.insert(sub_code, id_str);
            }
            let mut pkg = pkg;
            pkg["categoryId"] = json!(tag_id);
            pkg["categoryName"] = json!(display);
            merged.push(pkg);
        }
    }

    let normalized_best: Vec<Value> = raw_best
        .iter()
        .filter(|c| c.is_object())
        .map(|c| normalize_best_offer(c, &code_to_id))
        .collect();
    Ok(json!({"bestOffers": normalized_best, "availablePackages": merged}))
}

// ---------------------------------------------------------------------------
// Subscribe (port of AccountApi.subscribe). Sent exactly once, never
// auto-retried: a timeout means the outcome is unknown.
// ---------------------------------------------------------------------------

pub fn subscribe_body(account: &Account, pack: &Value) -> Result<Value> {
    let code = subscription_code(pack);
    let display = match pack.get("displayInfo") {
        Some(Value::Array(list)) => list.first().filter(|v| v.is_object()),
        other => other.filter(|v| v.is_object()),
    };
    let mut name = str_field(Some(pack), "ncellName");
    if name.is_empty() {
        name = str_field(Some(pack), "productName");
    }
    if name.is_empty() {
        name = str_field(display, "displayName");
    }
    let (present, price_raw) = explicit_price(pack);
    let price = if !present {
        String::new()
    } else {
        match price_raw {
            Some(Value::Null) | None => String::new(),
            Some(Value::String(s)) => s.trim().to_string(),
            Some(other) => other.to_string(),
        }
    };
    if code.is_empty() || name.is_empty() || price.is_empty() {
        return Err(ClaimError::msg(
            "Matched pack is missing subscription code, name, or price; not claiming",
        ));
    }
    if to_float(Some(&Value::String(price.clone()))) != Some(0.0) {
        return Err(ClaimError::msg(format!(
            "Matched pack price is {price:?}, not Rs. 0; not claiming"
        )));
    }
    Ok(json!({
        "productSubscriptionSummaryRequest": {
            "deviceId": account.device_id,
            "msisdn": account.msisdn,
            "subscriptionCode": code,
            "productName": name,
            "productPrice": price,
            "ncellProductName": name,
            "medium": "APP",
            "linkId": "0000000000000000",
            "termCode": 0,
            "useCoupon": false,
            "deeplinkClickId": "",
        },
        "requestHeader": request_header(&account.msisdn, "SUBSCRIBE", &account.device_id),
    }))
}

pub fn subscribe_success(status: u16, payload: &Value) -> bool {
    let desc = payload
        .get("responseHeader")
        .and_then(|h| h.get("responseDescDisplay"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let status_text = payload
        .get("productSubscriptionSummaryResponse")
        .and_then(|s| s.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    (200..=299).contains(&status) && (desc == "BIL1000" || status_text.eq_ignore_ascii_case("success"))
}

fn subscribe(account: &Account, pack: &Value) -> Result<Value> {
    let body = subscribe_body(account, pack)?;
    let (status, payload) = post_raw(
        "/v1.0/billingmgt/product/subscribe",
        &body,
        Some(&account.access_token),
    )?;
    if subscribe_success(status, &payload) {
        Ok(payload)
    } else {
        Err(build_api_error(status, &payload))
    }
}

// ---------------------------------------------------------------------------
// Check / claim / claim-all flows (shared by GUI + TUI, with history and
// notifications). Claim outcomes are values, not errors, so claim-all can
// report per-number results and continue.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum OutcomeKind {
    Claimed,
    AlreadyClaimed,
    Available, // dry-run / check found the pack
    NotAvailable,
    Tied,
    LoginNeeded,
    Failed,
}

#[derive(Debug, Clone)]
pub struct AccountOutcome {
    pub msisdn: String,
    pub label: String,
    pub kind: OutcomeKind,
    pub message: String,
    pub pack_title: String,
}

impl AccountOutcome {
    pub fn ok(&self) -> bool {
        matches!(
            self.kind,
            OutcomeKind::Claimed | OutcomeKind::AlreadyClaimed | OutcomeKind::Available
        )
    }
    pub fn exit_code(&self) -> i32 {
        match self.kind {
            OutcomeKind::Claimed | OutcomeKind::AlreadyClaimed | OutcomeKind::Available => 0,
            OutcomeKind::NotAvailable | OutcomeKind::Tied => 2,
            OutcomeKind::LoginNeeded => 3,
            OutcomeKind::Failed => 1,
        }
    }
    pub fn display_line(&self) -> String {
        let who = if self.label.is_empty() {
            mask_msisdn(&self.msisdn)
        } else {
            format!("{} ({})", self.label, mask_msisdn(&self.msisdn))
        };
        format!("{who}: {}", self.message)
    }
}

/// Check one account's catalog without claiming.
/// Ok(Some((title, description))) = pack available, Ok(None) = not yet,
/// Err(PackNotFound) = tie.
pub fn check_account(store: &mut Store, idx: usize) -> Result<Option<(String, String)>> {
    if !store.accounts[idx].logged_in() {
        return Err(ClaimError::LoginNeeded(
            "No saved login for this number. Log in with OTP first.".to_string(),
        ));
    }
    let plans = authenticated(store, idx, fetch_all_plans)?;
    let outcome = find_free_pack(&plans);
    match outcome.pack {
        Some(pack) => Ok(Some((
            pack_title(&pack),
            describe_pack(&pack, outcome.score.unwrap_or(0)),
        ))),
        None if outcome.tied => Err(ClaimError::PackNotFound(
            "Two different Rs. 0 / 1-day / 100MB packs tie; claiming nothing. Check the Packs tab in the app."
                .to_string(),
        )),
        None => Ok(None),
    }
}

/// Claim for one account. `dry_run` only checks. Records history and
/// notifies on claimed/failed (not on dry-run or already-claimed).
pub fn claim_account(store: &mut Store, idx: usize, force: bool, dry_run: bool) -> AccountOutcome {
    let account = store.accounts[idx].clone();
    let base = |kind: OutcomeKind, message: String, pack_title: String| AccountOutcome {
        msisdn: account.msisdn.clone(),
        label: account.label.clone(),
        kind,
        message,
        pack_title,
    };
    if !account.logged_in() {
        return base(
            OutcomeKind::LoginNeeded,
            "No saved login. Log in with OTP first.".to_string(),
            String::new(),
        );
    }
    let today = nepal_today();
    if !dry_run && !force && account.last_claim_date == today {
        return base(
            OutcomeKind::AlreadyClaimed,
            format!("Already claimed today ({today}); nothing to do."),
            String::new(),
        );
    }

    let plans = match authenticated(store, idx, fetch_all_plans) {
        Ok(plans) => plans,
        Err(err) => return failed_outcome(store, &base, err, dry_run),
    };
    let outcome = find_free_pack(&plans);
    let Some(pack) = outcome.pack else {
        if outcome.tied {
            let message = "Two different Rs. 0 / 1-day / 100MB packs tie; claiming nothing. Check the Packs tab in the app.".to_string();
            if !dry_run {
                store.append_history(&account.msisdn, "tied - claimed nothing", "");
            }
            return base(OutcomeKind::Tied, message, String::new());
        }
        let message = "Free 100MB pack is not in the catalog right now (it usually appears later in the day). Try again later.".to_string();
        if !dry_run {
            store.append_history(&account.msisdn, "not available yet", "");
        }
        return base(OutcomeKind::NotAvailable, message, String::new());
    };

    let title = pack_title(&pack);
    let description = describe_pack(&pack, outcome.score.unwrap_or(0));
    if dry_run {
        return base(
            OutcomeKind::Available,
            format!("Matched: {description}. Dry run: not subscribing."),
            title,
        );
    }
    // Re-verify right before subscribing.
    if crate::matcher::free_pack_score(&pack).is_none() {
        let err = ClaimError::msg(
            "Matched pack no longer passes the Rs. 0 / 1-day / 100MB checks; not claiming",
        );
        return failed_outcome(store, &base, err, dry_run);
    }
    // Make sure the token is fresh, then send subscribe exactly once.
    // No auto-retry: on failure the user decides whether to try again.
    if store.accounts[idx].is_expired() {
        if let Err(err) = refresh(store, idx) {
            return failed_outcome(store, &base, err, dry_run);
        }
    }
    let current = store.accounts[idx].clone();
    match subscribe(&current, &pack) {
        Ok(_) => {
            store.accounts[idx].last_claim_date = today.clone();
            store.accounts[idx].last_claim_code = subscription_code(&pack);
            let save_note = match store.save() {
                Ok(()) => String::new(),
                Err(e) => format!(" (warning: could not save claimed-today record: {e})"),
            };
            store.append_history(&account.msisdn, "claimed", &title);
            notify(
                "Ncell free 100MB claimed",
                &format!("{title} (100MB, Rs. 0) for {}", mask_msisdn(&account.msisdn)),
            );
            base(
                OutcomeKind::Claimed,
                format!(
                    "Claimed: {title} (100MB, Rs. 0) for {} on {today}.{save_note}",
                    mask_msisdn(&account.msisdn)
                ),
                title,
            )
        }
        Err(err) => failed_outcome(store, &base, err, dry_run),
    }
}

fn failed_outcome(
    store: &Store,
    base: &dyn Fn(OutcomeKind, String, String) -> AccountOutcome,
    err: ClaimError,
    dry_run: bool,
) -> AccountOutcome {
    let kind = match err {
        ClaimError::LoginNeeded(_) => OutcomeKind::LoginNeeded,
        _ => OutcomeKind::Failed,
    };
    let outcome = base(kind, err.to_string(), String::new());
    if !dry_run {
        store.append_history(&outcome.msisdn, &format!("failed: {err}"), "");
        notify(
            "Ncell free 100MB claim failed",
            &format!("{}: {err}", mask_msisdn(&outcome.msisdn)),
        );
    }
    outcome
}

/// Claim for every saved account, sequentially, continuing past failures.
pub fn claim_all(store: &mut Store, force: bool, dry_run: bool) -> Vec<AccountOutcome> {
    let mut outcomes = Vec::new();
    for idx in 0..store.accounts.len() {
        outcomes.push(claim_account(store, idx, force, dry_run));
    }
    outcomes
}

/// True when every logged-in account has claimed today (watch stop rule).
/// With no logged-in accounts, false: watch keeps waiting for a login.
pub fn all_claimed_today(store: &Store) -> bool {
    let logged_in: Vec<&Account> = store.accounts.iter().filter(|a| a.logged_in()).collect();
    !logged_in.is_empty() && logged_in.iter().all(|a| a.claimed_today())
}

/// Delete an account's saved tokens (keeps number, label and the
/// claimed-today record so a re-login cannot double-claim by accident).
/// See `Store::remove_account` and `Store::delete_all_saved_data`
/// for the stronger forms of logout.
pub fn logout(store: &mut Store, idx: usize) -> Result<()> {
    store.logout_account(idx)
}
