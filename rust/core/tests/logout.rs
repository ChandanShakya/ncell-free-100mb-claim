//! Full-logout behaviour: logout (delete tokens), remove account,
//! and logout-all / delete-all-saved-data. Fully offline.

use ncell_claim_core::client::{base_url, logout};
use ncell_claim_core::state::{Account, Store};
use std::path::PathBuf;

fn account(label: &str, msisdn: &str) -> Account {
    Account {
        label: label.to_string(),
        msisdn: msisdn.to_string(),
        device_id: "0123456789abcdef".to_string(),
        access_token: "access".to_string(),
        refresh_token: "refresh".to_string(),
        expires_at_ms: 1_900_000_000_000,
        last_claim_date: "2026-12-27".to_string(),
        last_claim_code: "FREE100".to_string(),
    }
}

fn temp_store(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!(
        "ncell-claim-logout-test-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");
    let mut store = Store::load(path.clone()).unwrap();
    store.upsert(account("Mom", "9800000000"));
    store.upsert(account("", "9811111111"));
    store.active_msisdn = "9800000000".to_string();
    store.save().unwrap();
    (dir, store)
}

#[test]
fn logout_deletes_tokens_but_keeps_account() {
    let (dir, mut store) = temp_store("logout");
    logout(&mut store, 0).unwrap();

    let account = &store.accounts[0];
    assert!(!account.logged_in());
    assert!(account.access_token.is_empty());
    assert!(account.refresh_token.is_empty());
    assert!(account.device_id.is_empty());
    assert_eq!(account.expires_at_ms, 0);
    // Number, label and claimed-today record survive a plain logout.
    assert_eq!(account.label, "Mom");
    assert_eq!(account.last_claim_date, "2026-12-27");
    // The other account is untouched, and it persisted.
    assert!(store.accounts[1].logged_in());
    let reloaded = Store::load(store.path.clone()).unwrap();
    assert!(!reloaded.accounts[0].logged_in());
    assert!(reloaded.accounts[1].logged_in());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_account_forgets_it_and_fixes_active() {
    let (dir, mut store) = temp_store("remove");

    // Removing the active account activates the next one.
    let removed = store.remove_account(0).unwrap();
    assert_eq!(removed.msisdn, "9800000000");
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.active_msisdn, "9811111111");

    // Removing the last account leaves no active account.
    store.remove_account(0).unwrap();
    assert!(store.accounts.is_empty());
    assert!(store.active_msisdn.is_empty());
    assert!(store.active_index().is_none());

    // Persisted: a fresh load sees no accounts.
    let reloaded = Store::load(store.path.clone()).unwrap();
    assert!(reloaded.accounts.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_non_active_keeps_active() {
    let (dir, mut store) = temp_store("remove-other");
    store.remove_account(1).unwrap();
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.active_msisdn, "9800000000");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delete_all_saved_data_keeps_history_unless_asked() {
    let (dir, mut store) = temp_store("delete-all");
    store.append_history("9800000000", "claimed", "Daily Free 100MB");
    // Stale instance file from the old local-web GUI.
    let instance = dir.join("gui-instance.json");
    std::fs::write(&instance, "{\"port\":1,\"token\":\"secret\"}").unwrap();
    assert!(store.path.exists());
    assert!(store.history_path().exists());

    let deleted = store.delete_all_saved_data(false).unwrap();
    assert_eq!(deleted, 2);
    assert!(store.accounts.is_empty());
    assert!(store.active_msisdn.is_empty());
    assert!(!store.path.exists(), "state file must be deleted");
    assert!(!instance.exists(), "stale gui-instance.json must be deleted");
    assert!(store.history_path().exists(), "history kept by default");

    // Deleting again (nothing saved) is fine, and history can go too.
    let deleted = store.delete_all_saved_data(true).unwrap();
    assert_eq!(deleted, 0);
    assert!(!store.history_path().exists());

    let reloaded = Store::load(store.path.clone()).unwrap();
    assert!(reloaded.accounts.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn base_url_defaults_to_ncell() {
    // The env override itself is exercised by the mock-server E2E;
    // here only the default (no override set in the test env).
    if std::env::var_os("NCELL_CLAIM_BASE_URL").is_none() {
        assert_eq!(
            base_url(),
            "https://sca.ncell.com.np/adl/et/telco/selfcare/ncell/api"
        );
    }
}
