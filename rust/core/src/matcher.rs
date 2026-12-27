//! Strict free-pack matcher: exact port of `PacksScreen.findFreeDailyDataPack`
//! (via the Python reference), plus the shared-fixture rules: structured
//! validity objects (`{duration:24, unit:"hours"}`) and rejection when the
//! title/description mention a conflicting data amount.
//!
//! A pack matches only if ALL hold:
//! - explicit price present (missing/blank never reads as Rs. 0) and == 0
//! - subscription code and a real name present
//! - validity exactly 1 day / 24 hours
//! - data exactly 100MB (structured account, or "100MB" in title/description
//!   when unstructured; 1000MB never matches; any other MB/GB amount in the
//!   title/description rejects the pack)
//! - category is not plain VOICE/SMS
//! Two different packs tied at the top score => claim nothing.

use crate::{str_field, to_float, to_int_like, Value};
use std::collections::HashMap;

pub fn pack_title(pkg: &Value) -> String {
    let display = pkg.get("displayInfo");
    let name = str_field(display, "displayName");
    if !name.is_empty() {
        return name;
    }
    let name = str_field(Some(pkg), "ncellName");
    if !name.is_empty() {
        return name;
    }
    "Ncell Pack".to_string()
}

pub fn pack_desc(pkg: &Value) -> String {
    let raw = str_field(pkg.get("displayInfo"), "description");
    // Strip HTML tags, collapse whitespace (Python: re.sub both).
    let mut text = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn subscription_code(pkg: &Value) -> String {
    let code = str_field(pkg.get("techInfo"), "subscriptionCode");
    if !code.is_empty() {
        return code;
    }
    str_field(Some(pkg), "subscriptionCode")
}

/// (present, raw value). Missing price must never read as Rs. 0.
pub fn explicit_price(pkg: &Value) -> (bool, Option<&Value>) {
    if let Some(offering) = pkg.get("productOfferingPrice") {
        if offering.is_object() {
            if let Some(price) = offering.get("price") {
                return (true, Some(price));
            }
        }
    }
    if let Some(list) = pkg.get("productOfferingPriceList").and_then(|v| v.as_array()) {
        if let Some(first) = list.first() {
            if first.is_object() {
                if let Some(price) = first.get("price") {
                    return (true, Some(price));
                }
            }
        }
    }
    (false, None)
}

fn validity_amount_is_one_day(amount: f64, unit_upper: &str) -> bool {
    match unit_upper {
        "DAY" | "DAYS" => amount == 1.0,
        "HOUR" | "HOURS" | "HR" | "HRS" => amount == 24.0,
        _ => false,
    }
}

pub fn is_exactly_one_day(pkg: &Value) -> bool {
    let Some(tech) = pkg.get("techInfo").filter(|v| v.is_object()) else {
        return false;
    };
    // Structured validity: {"duration": 24, "unit": "hours"} (also accept
    // value/amount + uom/unit spellings).
    if let Some(validity) = tech.get("validity").filter(|v| v.is_object()) {
        let amount = ["duration", "value", "amount"]
            .iter()
            .find_map(|k| to_float(validity.get(k)));
        let unit = ["unit", "uom", "validityUom"]
            .iter()
            .map(|k| str_field(Some(validity), k))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        return match amount {
            Some(amount) => validity_amount_is_one_day(amount, &unit.to_uppercase()),
            None => false,
        };
    }
    let value = str_field(Some(tech), "validity");
    let uom = str_field(Some(tech), "validityUom");
    if let Some(number) = value.parse::<f64>().ok().filter(|n| n.is_finite()) {
        return validity_amount_is_one_day(number, &uom.to_uppercase());
    }
    // "1 DAY" / "24 Hours" combined form.
    let value = value.trim();
    let split = value.find(|c: char| c.is_alphabetic());
    let Some(split) = split else { return false };
    let (amount, unit) = value.split_at(split);
    let Ok(amount) = amount.trim().parse::<f64>() else {
        return false;
    };
    let unit = unit.trim();
    if unit.is_empty() || !unit.chars().all(|c| c.is_alphabetic()) {
        return false;
    }
    validity_amount_is_one_day(amount, &unit.to_uppercase())
}

pub fn structured_data_mb(pkg: &Value) -> Option<f64> {
    let accounts = pkg.get("accounts")?.as_array()?;
    for account in accounts {
        if !account.is_object() {
            continue;
        }
        if !str_field(Some(account), "accountType")
            .to_uppercase()
            .contains("DATA")
        {
            continue;
        }
        let amount_text = str_field(Some(account), "amount").replace(',', "");
        let Some(amount) = amount_text.parse::<f64>().ok().filter(|n| n.is_finite()) else {
            continue;
        };
        return match str_field(Some(account), "amountUom").to_uppercase().as_str() {
            "MB" | "" => Some(amount),
            "GB" => Some(amount * 1024.0),
            "KB" => Some(amount / 1024.0),
            _ => None,
        };
    }
    None
}

/// Every data amount mentioned in text, converted to MB.
/// Matches `100MB`, `100 MB`, `1.5GB`, `512KB` (word boundary after unit,
/// number not preceded by another digit, so 1000MB is one amount of 1000).
pub fn text_data_amounts_mb(text: &str) -> Vec<f64> {
    let bytes: Vec<char> = text.chars().collect();
    let mut amounts = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == '.') {
                i += 1;
            }
            let number: String = bytes[start..i].iter().collect();
            let mut j = i;
            while j < bytes.len() && bytes[j] == ' ' {
                j += 1;
            }
            let unit: String = bytes[j..]
                .iter()
                .take(2)
                .collect::<String>()
                .to_uppercase();
            let after = bytes.get(j + 2);
            let boundary = after.map(|c| !c.is_alphanumeric()).unwrap_or(true);
            if boundary {
                if let Ok(amount) = number.parse::<f64>() {
                    match unit.as_str() {
                        "MB" => amounts.push(amount),
                        "GB" => amounts.push(amount * 1024.0),
                        "KB" => amounts.push(amount / 1024.0),
                        _ => {}
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    amounts
}

pub fn free_pack_score(pkg: &Value) -> Option<i64> {
    let (present, price_raw) = explicit_price(pkg);
    if !present {
        return None;
    }
    let price = to_float(price_raw)?;
    if price != 0.0 {
        return None;
    }
    if subscription_code(pkg).is_empty() || pack_title(pkg) == "Ncell Pack" {
        return None;
    }
    if !is_exactly_one_day(pkg) {
        return None;
    }
    // Any conflicting data amount in title/description rejects the pack,
    // even when a structured account says 100MB (conservative: claim
    // nothing rather than guess which amount is real).
    let text = format!("{}\n{}", pack_title(pkg), pack_desc(pkg));
    let amounts = text_data_amounts_mb(&text);
    if amounts.iter().any(|a| *a != 100.0) {
        return None;
    }
    let mut score = 0i64;
    match structured_data_mb(pkg) {
        Some(mb) if mb == 100.0 => score += 4,
        Some(_) => return None,
        None => {
            if !amounts.iter().any(|a| *a == 100.0) {
                return None;
            }
            score += 2;
        }
    }
    let category = str_field(Some(pkg), "categoryName");
    if category.to_uppercase().contains("DATA") || category.eq_ignore_ascii_case("best offer") {
        score += 1;
    }
    let category_upper = category.to_uppercase();
    if category_upper == "VOICE" || category_upper == "SMS" {
        return None;
    }
    let title = pack_title(pkg).to_lowercase();
    if title.contains("free") || title.contains("daily") {
        score += 1;
    }
    if to_int_like(pkg.get("dailyLimit")) == 1 {
        score += 1;
    }
    Some(score)
}

#[derive(Debug, Clone)]
pub struct MatchOutcome {
    pub pack: Option<Value>,
    pub score: Option<i64>,
    pub tied: bool,
}

/// Find the single best free pack across availablePackages + bestOffers,
/// deduped by subscription code. A tie returns pack=None, tied=true.
pub fn find_free_pack(plans: &Value) -> MatchOutcome {
    let mut by_code: HashMap<String, (Value, i64)> = HashMap::new();
    for key in ["availablePackages", "bestOffers"] {
        let Some(entries) = plans.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        for pkg in entries {
            if !pkg.is_object() {
                continue;
            }
            let Some(score) = free_pack_score(pkg) else {
                continue;
            };
            let code = subscription_code(pkg);
            match by_code.get(&code) {
                Some((_, existing)) if *existing >= score => {}
                _ => {
                    by_code.insert(code, (pkg.clone(), score));
                }
            }
        }
    }
    let mut ranked: Vec<(Value, i64)> = by_code.into_values().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    match ranked.len() {
        0 => MatchOutcome { pack: None, score: None, tied: false },
        _ if ranked.len() > 1 && ranked[0].1 == ranked[1].1 => MatchOutcome {
            pack: None,
            score: Some(ranked[0].1),
            tied: true,
        },
        _ => {
            let (pack, score) = ranked.into_iter().next().unwrap();
            MatchOutcome { pack: Some(pack), score: Some(score), tied: false }
        }
    }
}

pub fn describe_pack(pack: &Value, score: i64) -> String {
    let tech = pack.get("techInfo");
    let validity = format!(
        "{} {}",
        str_field(tech, "validity"),
        str_field(tech, "validityUom")
    )
    .trim()
    .to_string();
    let (_, price_raw) = explicit_price(pack);
    let price = price_raw.map(|v| v.to_string()).unwrap_or_default();
    format!(
        "{:?} code={} price={} validity={:?} category={:?} score={}",
        pack_title(pack),
        subscription_code(pack),
        price,
        validity,
        str_field(Some(pack), "categoryName"),
        score
    )
}
