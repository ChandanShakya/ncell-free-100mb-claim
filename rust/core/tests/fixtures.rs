//! Shared matcher fixtures (../../shared/matcher-fixtures.json) plus
//! subscribe-body, state, history and time unit checks. Fully offline.

use ncell_claim_core::client::{subscribe_body, subscribe_success};
use ncell_claim_core::matcher::{find_free_pack, subscription_code};
use ncell_claim_core::state::{Account, Store};
use ncell_claim_core::{mask_msisdn, nepal_date_at, normalize_msisdn};
use serde_json::{json, Value};
use std::path::PathBuf;

#[test]
fn shared_matcher_fixtures() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../shared/matcher-fixtures.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let fixtures: Value = serde_json::from_str(&text).expect("fixtures are valid JSON");
    let cases = fixtures["cases"].as_array().expect("cases list");
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        let outcome = find_free_pack(&case["catalog"]);
        let expected_code = case["expected"]["matchCode"].as_str();
        let expected_tied = case["expected"]["tied"].as_bool().unwrap_or(false);
        assert_eq!(outcome.tied, expected_tied, "case {name}: tied");
        match (outcome.pack, expected_code) {
            (Some(pack), Some(code)) => {
                assert_eq!(subscription_code(&pack), code, "case {name}: matchCode")
            }
            (None, None) => {}
            (pack, code) => panic!(
                "case {name}: expected matchCode {code:?}, got pack {:?}",
                pack.map(|p| subscription_code(&p))
            ),
        }
    }
}

#[test]
fn self_test_passes() {
    let passed = ncell_claim_core::self_test().expect("self-test checks");
    assert!(passed >= 20, "expected at least 20 checks, got {passed}");
}

#[test]
fn subscribe_body_fields() {
    let account = Account {
        msisdn: "9800000000".to_string(),
        device_id: "0123456789abcdef".to_string(),
        ..Default::default()
    };
    let pack = json!({
        "ncellName": "Daily Free 100MB",
        "productOfferingPrice": {"price": "0"},
        "techInfo": {"subscriptionCode": "FREE100"},
    });
    let body = subscribe_body(&account, &pack).expect("body");
    let s = &body["productSubscriptionSummaryRequest"];
    assert_eq!(s["deviceId"], json!("0123456789abcdef"));
    assert_eq!(s["msisdn"], json!("9800000000"));
    assert_eq!(s["subscriptionCode"], json!("FREE100"));
    assert_eq!(s["productName"], json!("Daily Free 100MB"));
    assert_eq!(s["productPrice"], json!("0"));
    assert_eq!(s["ncellProductName"], json!("Daily Free 100MB"));
    assert_eq!(s["medium"], json!("APP"));
    assert_eq!(s["linkId"], json!("0000000000000000"));
    assert_eq!(s["termCode"], json!(0));
    assert_eq!(s["useCoupon"], json!(false));
    assert_eq!(s["deeplinkClickId"], json!(""));
    assert_eq!(body["requestHeader"]["action"], json!("SUBSCRIBE"));
    assert_eq!(body["requestHeader"]["appVersion"], json!("8.4.0.0"));
    assert_eq!(body["requestHeader"]["channel"], json!("sca"));
    assert_eq!(body["requestHeader"]["deviceType"], json!("android"));

    // Paid or priceless packs are refused before any network call.
    let paid = json!({
        "ncellName": "Paid",
        "productOfferingPrice": {"price": "10"},
        "techInfo": {"subscriptionCode": "PAID"},
    });
    assert!(subscribe_body(&account, &paid).is_err());
    let priceless = json!({
        "ncellName": "No price",
        "techInfo": {"subscriptionCode": "NOPRICE"},
    });
    assert!(subscribe_body(&account, &priceless).is_err());
}

#[test]
fn subscribe_success_predicate() {
    assert!(subscribe_success(
        200,
        &json!({"responseHeader": {"responseDescDisplay": "BIL1000"}})
    ));
    assert!(subscribe_success(
        201,
        &json!({"productSubscriptionSummaryResponse": {"status": "success"}})
    ));
    assert!(!subscribe_success(
        200,
        &json!({"responseHeader": {"responseDescDisplay": "BIL2001"}})
    ));
    assert!(!subscribe_success(
        500,
        &json!({"responseHeader": {"responseDescDisplay": "BIL1000"}})
    ));
}

#[test]
fn msisdn_and_nepal_date() {
    assert_eq!(normalize_msisdn("+977 98-00000000").unwrap(), "9800000000");
    assert_eq!(normalize_msisdn("9779800000000").unwrap(), "9800000000");
    assert!(normalize_msisdn("12345").is_err());
    assert!(normalize_msisdn("8800000000").is_err());
    assert_eq!(mask_msisdn("9800000000"), "98******00");
    // 2026-12-27T00:00:00Z is 05:45 in Kathmandu, same date.
    assert_eq!(nepal_date_at(1_798_329_600), "2026-12-27");
    // 2026-12-26T18:30:00Z is 2026-12-27T00:15 in Kathmandu.
    assert_eq!(nepal_date_at(1_798_309_800), "2026-12-27");
    // 2026-12-26T18:14:59Z is still 2026-12-26 in Kathmandu.
    assert_eq!(nepal_date_at(1_798_308_899), "2026-12-26");
}

#[test]
fn multi_account_state_round_trip_and_history() {
    let dir = std::env::temp_dir().join(format!("ncell-claim-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");

    // Legacy single-account shape (Python script) migrates.
    std::fs::write(
        &path,
        r#"{"msisdn":"9800000000","deviceId":"abc","accessToken":"tok","refreshToken":"ref","expiresAtMs":0,"lastClaimDate":"","lastClaimCode":""}"#,
    )
    .unwrap();
    let mut store = Store::load(path.clone()).unwrap();
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.active_msisdn, "9800000000");

    store.upsert(Account {
        label: "Mom".to_string(),
        msisdn: "9811111111".to_string(),
        access_token: "tok2".to_string(),
        ..Default::default()
    });
    store.active_msisdn = "9811111111".to_string();
    store.save().unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "state file must be 0600");
    }

    let reloaded = Store::load(path).unwrap();
    assert_eq!(reloaded.accounts.len(), 2);
    assert_eq!(reloaded.active_index(), Some(1));
    assert_eq!(reloaded.accounts[1].label, "Mom");
    assert!(reloaded.accounts[0].logged_in());

    // History: masked number, no tokens.
    reloaded.append_history("9800000000", "claimed", "Daily Free 100MB");
    let history = reloaded.read_history(10);
    assert_eq!(history.len(), 1);
    assert!(history[0].contains("98******00"), "{}", history[0]);
    assert!(history[0].contains("claimed"));
    assert!(!history[0].contains("tok"));

    let _ = std::fs::remove_dir_all(&dir);
}
