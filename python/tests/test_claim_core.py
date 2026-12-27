#!/usr/bin/env python3
"""Offline tests: shared matcher fixtures, subscribe body, multi-account
state, history, file lock, full logout, GUI settings. No network, no real account.

Run:  python3 -m unittest discover -s python/tests -v
  or: python3 python/tests/test_claim_core.py
"""

import json
import os
import stat
import sys
import tempfile
import threading
import unittest
from pathlib import Path

PYTHON_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(PYTHON_DIR))
sys.path.insert(0, str(PYTHON_DIR / "gui"))
import claim_core as core  # noqa: E402


def pack(code, price="0", validity="1", uom="DAY", data_mb="100",
         name="Daily Free 100MB", category="DATA & VOICE", description=""):
    pkg = {
        "ncellName": name,
        "categoryName": category,
        "displayInfo": {"displayName": name, "description": description},
        "techInfo": {"subscriptionCode": code, "validity": validity,
                     "validityUom": uom},
    }
    if price is not None:
        pkg["productOfferingPrice"] = {"price": price}
    if data_mb is not None:
        pkg["accounts"] = [{"accountType": "DATA", "amount": data_mb,
                            "amountUom": "MB"}]
    return pkg


class MatcherFixturesTest(unittest.TestCase):
    def test_shared_fixtures_all_pass(self):
        passed, failed = core.run_fixture_cases()
        self.assertEqual(failed, [])
        self.assertGreaterEqual(passed, 14)

    def test_structured_validity_matches(self):
        catalog = {"availablePackages": [pack(
            "STRUCT24", data_mb=None, name="Free Data", description="100MB",
            validity={"duration": 24, "unit": "hours"}, uom="")]}
        matched, _score, tied = core.find_free_pack(catalog)
        self.assertIsNotNone(matched)
        self.assertFalse(tied)

    def test_conflicting_mb_rejected(self):
        catalog = {"availablePackages": [pack(
            "CONFLICT", data_mb=None, name="Free 100MB Daily",
            description="50MB")]}
        matched, _score, _tied = core.find_free_pack(catalog)
        self.assertIsNone(matched)

    def test_tie_claims_nothing(self):
        catalog = {"availablePackages": [pack("A100"), pack("B100")]}
        matched, _score, tied = core.find_free_pack(catalog)
        self.assertIsNone(matched)
        self.assertTrue(tied)


class SubscribeBodyTest(unittest.TestCase):
    def setUp(self):
        self.state = core.State(msisdn="9800000000",
                                device_id="0123456789abcdef")

    def test_exact_fields(self):
        body = core.subscribe_body(self.state, pack("FREE100"))
        summary = body["productSubscriptionSummaryRequest"]
        self.assertEqual(summary["subscriptionCode"], "FREE100")
        self.assertEqual(summary["productPrice"], "0")
        self.assertEqual(summary["medium"], "APP")
        self.assertEqual(summary["linkId"], "0" * 16)
        self.assertEqual(summary["termCode"], 0)
        self.assertIs(summary["useCoupon"], False)
        self.assertEqual(summary["msisdn"], "9800000000")
        self.assertEqual(body["requestHeader"]["action"], "SUBSCRIBE")
        self.assertEqual(body["requestHeader"]["appVersion"], core.APP_VERSION)

    def test_paid_pack_refused(self):
        with self.assertRaises(core.ClaimError):
            core.subscribe_body(self.state, pack("PAID", price="10"))


class StateAndAccountsTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name) / "ncell-free-100mb" / "state.json"

    def tearDown(self):
        self.tmp.cleanup()

    def test_multi_account_round_trip_and_permissions(self):
        store = core.AccountStore.load(self.path)
        a = store.ensure("9800000001", "Me")
        a.access_token = "token-a"
        b = store.ensure("9800000002", "Mom")
        b.access_token = "token-b"
        b.last_claim_date = core.nepal_today()
        store.set_active("9800000001")
        if os.name == "posix":
            self.assertEqual(stat.S_IMODE(self.path.stat().st_mode), 0o600)
        loaded = core.AccountStore.load(self.path)
        self.assertEqual([x.label for x in loaded.accounts], ["Me", "Mom"])
        self.assertEqual(loaded.active().msisdn, "9800000001")
        self.assertTrue(loaded.get("9800000002").claimed_today())
        self.assertFalse(loaded.get("9800000001").claimed_today())

    def test_legacy_single_account_migrates(self):
        self.path.parent.mkdir(parents=True)
        self.path.write_text(json.dumps({
            "msisdn": "9800000001", "deviceId": "abc",
            "accessToken": "t", "refreshToken": "r",
            "expiresAtMs": 0, "lastClaimDate": "", "lastClaimCode": "",
        }))
        store = core.AccountStore.load(self.path)
        self.assertEqual(len(store.accounts), 1)
        self.assertTrue(store.active().logged_in)
        store.save()
        data = json.loads(self.path.read_text())
        self.assertEqual(data["version"], 2)
        self.assertEqual(data["accounts"][0]["msisdn"], "9800000001")

    def test_delete_account_and_logout(self):
        store = core.AccountStore.load(self.path)
        a = store.ensure("9800000001")
        a.access_token = "t"
        b = store.ensure("9800000002")
        b.access_token = "t2"
        store.save()
        core.logout(store.get("9800000001"))
        loaded = core.AccountStore.load(self.path)
        self.assertFalse(loaded.get("9800000001").logged_in)
        self.assertTrue(loaded.get("9800000002").logged_in)
        core.delete_state(loaded.get("9800000002"))
        loaded = core.AccountStore.load(self.path)
        self.assertEqual([x.msisdn for x in loaded.accounts], ["9800000001"])

    def test_state_path_override(self):
        old = os.environ.get("NCELL_CLAIM_STATE")
        os.environ["NCELL_CLAIM_STATE"] = str(self.path)
        try:
            self.assertEqual(core.default_state_path(), self.path)
        finally:
            if old is None:
                del os.environ["NCELL_CLAIM_STATE"]
            else:
                os.environ["NCELL_CLAIM_STATE"] = old

    def test_file_lock_excludes_second_holder(self):
        first = core.FileLock(self.path).acquire()
        try:
            with self.assertRaises(core.AlreadyRunning):
                core.FileLock(self.path).acquire()
        finally:
            first.release()
        core.FileLock(self.path).acquire().release()  # free again


class HistoryAndClaimFlowTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name) / "state.json"
        self.store = core.AccountStore.load(self.path)
        self.account = self.store.ensure("9800000001", "Me")
        self.account.access_token = "token"
        self.account.device_id = "0123456789abcdef"
        self.store.save()

    def tearDown(self):
        self.tmp.cleanup()

    def test_already_claimed_short_circuits_and_logs(self):
        self.account.last_claim_date = core.nepal_today()
        result = core.check_and_claim(self.account)
        self.assertEqual(result["status"], "already_claimed")
        history = core.read_history(self.path)
        self.assertEqual(history[0]["result"], "already_claimed")
        self.assertEqual(history[0]["number"], "98******01")
        raw = core.history_path(self.path).read_text()
        self.assertNotIn("token", raw)
        self.assertNotIn("9800000001", raw)

    def test_dry_run_match_with_stubbed_catalog(self):
        original = core.fetch_all_plans
        core.fetch_all_plans = lambda state: {"availablePackages": [pack("FREE100")]}
        try:
            result = core.check_and_claim(self.account, dry_run=True)
        finally:
            core.fetch_all_plans = original
        self.assertEqual(result["status"], "dry_run_match")
        self.assertEqual(core.read_history(self.path)[0]["pack"],
                         "Daily Free 100MB")

    def test_claim_all_continues_past_failure(self):
        other = self.store.ensure("9800000002", "Mom")  # not logged in
        self.account.last_claim_date = core.nepal_today()
        self.store.save()
        results = core.claim_all(self.store)
        self.assertEqual([r["status"] for r in results],
                         ["already_claimed", "error"])
        self.assertEqual(other.label, "Mom")


class FullLogoutTest(unittest.TestCase):
    def test_logout_all_deletes_state_keeps_history_by_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "state.json"
            store = core.AccountStore.load(path)
            for msisdn in ("9800000001", "9800000002"):
                account = store.ensure(msisdn)
                account.access_token = "t"
                account.refresh_token = "r"
            store.save()
            core.append_history(path, store.active(), "claimed", "Daily Free 100MB")
            self.assertTrue(path.exists())
            count = core.logout_all(store)
            self.assertEqual(count, 2)
            self.assertFalse(path.exists())
            self.assertEqual(core.AccountStore.load(path).accounts, [])
            self.assertTrue(core.history_path(path).exists())

    def test_logout_all_can_delete_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "state.json"
            store = core.AccountStore.load(path)
            store.ensure("9800000001").access_token = "t"
            store.save()
            core.append_history(path, store.active(), "claimed")
            core.logout_all(store, include_history=True)
            self.assertFalse(path.exists())
            self.assertFalse(core.history_path(path).exists())


class GuiSettingsTest(unittest.TestCase):
    def test_close_choice_and_command_round_trip(self):
        import ncell_claim_gui as gui
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "state.json"
            gui.save_settings(path, {"closeAction": "background", "lang": "ne"})
            self.assertEqual(gui.load_settings(path)["closeAction"], "background")
            self.assertTrue(gui.send_command(path, "open"))
            self.assertEqual(gui.command_path(path).read_text(), "open")


if __name__ == "__main__":
    unittest.main(verbosity=2)
