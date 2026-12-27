#!/usr/bin/env python3
"""Mock Ncell self-care API for offline end-to-end tests. Stdlib only.

Usage: python3 mock_ncell.py [--port 8799] [--scenario pack|nopack|tie|claim-fail]

Point a claim tool at it by overriding its base URL env var if supported
(NCELL_CLAIM_BASE_URL), otherwise use it from tests that inject the URL.
OTP is always 123456. Tokens are fake. No real account is touched.
"""
import argparse
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SCENARIO = "pack"

FREE_PACK = {
    "id": "1001",
    "ncellName": "Daily Free 100MB",
    "categoryName": "DATA & VOICE",
    "displayInfo": {"displayName": "Daily Free 100MB", "description": ""},
    "productOfferingPrice": {"price": "0"},
    "techInfo": {"subscriptionCode": "FREE100", "validity": "1", "validityUom": "DAY"},
    "accounts": [{"accountType": "DATA", "amount": "100", "amountUom": "MB"}],
}
TIE_PACK = dict(FREE_PACK, id="1002",
                techInfo={"subscriptionCode": "FREE100B", "validity": "1", "validityUom": "DAY"})


def ok(extra=None):
    body = {"responseHeader": {"responseCode": "200", "responseDescDisplay": "Success"}}
    if extra:
        body.update(extra)
    return body


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b"{}"
        try:
            req = json.loads(raw or b"{}")
        except ValueError:
            req = {}
        path = self.path
        if path.endswith("/v1.0/user/otp/generate"):
            return self.reply(200, ok({"generateOTPResponse": {"status": "success"}}))
        if path.endswith("/v1.0/user/otp/validate"):
            otp = (((req.get("validateOTPRequest") or {}).get("otpDetail") or {}).get("otp"))
            if otp != "123456":
                return self.reply(200, {"responseHeader": {"responseCode": "400", "responseDescDisplay": "LGN2003"}})
            return self.reply(200, ok({"validateOTPResponse": {
                "accessToken": "mock-access", "refreshToken": "mock-refresh", "expiresIn": 3600}}))
        if path.endswith("/v1.0/user/refresh/token"):
            return self.reply(200, ok({"refreshTokenResponse": {
                "accessToken": "mock-access-2", "refreshToken": "mock-refresh-2", "expiresIn": 3600}}))
        if self.headers.get("Authorization") not in ("Bearer mock-access", "Bearer mock-access-2"):
            return self.reply(401, {"responseHeader": {"responseCode": "401", "responseDescDisplay": "LGN2001"}})
        if path.endswith("/v1.0/campaignmgt/campaigns/query/v2"):
            return self.reply(200, ok({"subscriberEligibleCampaigns": []}))
        if path.endswith("/v1.0/query/category"):
            return self.reply(200, ok({"categoryList": [
                {"id": 11, "name": "GSM_DATA", "displayName": "DATA",
                 "tags": [{"id": 111, "name": "all packs"}]}]}))
        if path.endswith("/v1.0/product/category-plans"):
            packs = {"pack": [FREE_PACK], "nopack": [], "tie": [FREE_PACK, TIE_PACK],
                     "claim-fail": [FREE_PACK]}[SCENARIO]
            return self.reply(200, ok({"availablePackages": packs}))
        if path.endswith("/v1.0/billingmgt/product/subscribe"):
            if SCENARIO == "claim-fail":
                return self.reply(200, {"responseHeader": {"responseCode": "400", "responseDescDisplay": "BIL2001"}})
            return self.reply(200, {
                "responseHeader": {"responseCode": "200", "responseDescDisplay": "BIL1000"},
                "productSubscriptionSummaryResponse": {"status": "success"}})
        return self.reply(404, {"responseHeader": {"responseCode": "404", "responseDescDisplay": "NOTFOUND"}})


def main():
    global SCENARIO
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8799)
    parser.add_argument("--scenario", choices=["pack", "nopack", "tie", "claim-fail"], default="pack")
    args = parser.parse_args()
    SCENARIO = args.scenario
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"Mock Ncell API on http://127.0.0.1:{args.port} scenario={SCENARIO} OTP=123456")
    server.serve_forever()


if __name__ == "__main__":
    main()
