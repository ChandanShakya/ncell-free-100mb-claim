"""Shared core for the Python GUI/TUI Ncell daily free 100MB claim tools.

Stdlib only, Python 3.9+. Claim-only: OTP login -> fetch Best Offers +
category plans -> strict matcher (explicit Rs. 0, exactly 1 day, exactly
100MB; a tie or a conflicting MB amount claims nothing) ->
POST /v1.0/billingmgt/product/subscribe. No balance, no pack browsing,
no auto-retry of a claim.

WARNING: Ncell allows ONE session per number (verified 2026-12-27) --
logging in here logs the phone app out, and logging back into the app
kills these tokens. Pick one: this tool OR the app, not both.

Tokens live in the platform state dir (Linux: ~/.local/state/
ncell-free-100mb/state.json, mode 0600; override with NCELL_CLAIM_STATE).
Never commit or share the state file. Unofficial; not affiliated with Ncell.
"""

import getpass
import json
import math
import os
import platform
import shutil
import subprocess
import re
import socket
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
from pathlib import Path

# NCELL_CLAIM_BASE_URL override exists for offline mock-server testing.
BASE_URL = os.environ.get(
    "NCELL_CLAIM_BASE_URL",
    "https://sca.ncell.com.np/adl/et/telco/selfcare/ncell/api")
APP_VERSION = "8.4.0.0"
DEVICE_MODEL = os.environ.get("NCELL_DEVICE_MODEL", "Android")
ACCESS_EXPIRED_CODES = {"LGN2001", "LGN2002", "IMG5001"}
SESSION_DEAD_CODES = {"LGN2004", "CAU2008"}


class ClaimError(Exception):
    exit_code = 1


class LoginNeeded(ClaimError):
    exit_code = 3


class PackNotFound(ClaimError):
    exit_code = 2


class NetworkError(ClaimError):
    pass


class ApiError(ClaimError):
    def __init__(self, status, code, desc=""):
        self.status = status
        self.code = code
        self.desc = desc
        msg = f"Ncell API error: HTTP {status}, code {code}"
        if desc and desc != code:
            msg += f" ({desc})"
        super().__init__(msg)


# --------------------------------------------------------------------------
# Small JSON helpers (port of the app's JsonExt.str)
# --------------------------------------------------------------------------

def str_field(obj, key):
    if not isinstance(obj, dict):
        return ""
    value = obj.get(key)
    if value is None:
        return ""
    text = value.strip() if isinstance(value, str) else str(value).strip()
    return "" if text.lower() == "null" else text


def to_float(value):
    if isinstance(value, bool) or value is None:
        return None
    try:
        number = float(str(value).strip())
    except (TypeError, ValueError):
        return None
    return number if math.isfinite(number) else None


def to_int_like(value):
    number = to_float(value)
    return int(number) if number is not None else 0


def parse_long_id(value):
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        return int(value)
    if isinstance(value, str):
        try:
            return int(value.strip())
        except ValueError:
            return None
    return None


def normalize_msisdn(raw):
    clean = re.sub(r"[\s-]", "", raw or "")
    if clean.startswith("+977"):
        clean = clean[4:]
    elif clean.startswith("977") and len(clean) == 13:
        clean = clean[3:]
    if len(clean) != 10 or not clean.startswith("9") or not clean.isdigit():
        raise ClaimError("Enter a valid 10-digit Ncell mobile number")
    return clean


def mask_msisdn(msisdn):
    return f"{msisdn[:2]}******{msisdn[-2:]}" if len(msisdn) == 10 else "***"


def nepal_now():
    try:
        from zoneinfo import ZoneInfo

        return datetime.now(ZoneInfo("Asia/Kathmandu"))
    except Exception:
        # Windows Python often has no tzdata; Nepal is fixed UTC+05:45
        # (no DST), so the fixed offset is exact.
        return datetime.now(timezone(timedelta(hours=5, minutes=45)))


def nepal_today():
    return nepal_now().date().isoformat()


# --------------------------------------------------------------------------
# State (tokens + last claim), stored 0600 with atomic replace
# --------------------------------------------------------------------------

@dataclass
class State:
    msisdn: str = ""
    device_id: str = ""
    access_token: str = ""
    refresh_token: str = ""
    expires_at_ms: int = 0
    last_claim_date: str = ""
    last_claim_code: str = ""
    label: str = ""
    _store: object = field(default=None, repr=False, compare=False)
    path: Path = field(default_factory=lambda: default_state_path(), repr=False)

    @classmethod
    def load(cls, path):
        if not path.exists():
            return cls(path=path)
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            raise ClaimError(f"State file is unreadable ({path}): {exc}") from exc
        if not isinstance(data, dict):
            raise ClaimError(f"State file is not a JSON object: {path}")
        return cls.from_dict(data, path)

    @classmethod
    def from_dict(cls, data, path):
        return cls(
            msisdn=str(data.get("msisdn") or ""),
            device_id=str(data.get("deviceId") or ""),
            access_token=str(data.get("accessToken") or ""),
            refresh_token=str(data.get("refreshToken") or ""),
            expires_at_ms=to_int_like(data.get("expiresAtMs")),
            last_claim_date=str(data.get("lastClaimDate") or ""),
            last_claim_code=str(data.get("lastClaimCode") or ""),
            label=str(data.get("label") or ""),
            path=path,
        )

    def to_dict(self):
        return {
            "msisdn": self.msisdn,
            "label": self.label,
            "deviceId": self.device_id,
            "accessToken": self.access_token,
            "refreshToken": self.refresh_token,
            "expiresAtMs": self.expires_at_ms,
            "lastClaimDate": self.last_claim_date,
            "lastClaimCode": self.last_claim_code,
        }

    @property
    def display_name(self):
        masked = mask_msisdn(self.msisdn) if self.msisdn else "(no number)"
        return f"{self.label} ({masked})" if self.label else masked

    @property
    def logged_in(self):
        return bool(self.msisdn and self.access_token)

    def claimed_today(self):
        return self.last_claim_date == nepal_today()

    def save(self):
        if self._store is not None:
            self._store.save()
            return
        self.path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        try:
            os.chmod(self.path.parent, 0o700)
        except OSError:
            pass
        payload = self.to_dict()
        fd, tmp_name = tempfile.mkstemp(dir=self.path.parent, prefix=".state-", suffix=".tmp")
        try:
            os.fchmod(fd, 0o600)
            with os.fdopen(fd, "w", encoding="utf-8") as handle:
                json.dump(payload, handle)
                handle.write("\n")
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(tmp_name, self.path)
            os.chmod(self.path, 0o600)
        except BaseException:
            try:
                os.unlink(tmp_name)
            except OSError:
                pass
            raise

    def is_expired(self):
        return bool(self.expires_at_ms) and time.time() * 1000 + 30_000 >= self.expires_at_ms


def default_state_path():
    override = os.environ.get("NCELL_CLAIM_STATE")
    if override:
        return Path(override).expanduser()
    system = platform.system()
    if system == "Windows":
        appdata = os.environ.get("APPDATA")
        base = Path(appdata) if appdata else Path.home() / "AppData" / "Roaming"
    elif system == "Darwin":
        base = Path.home() / "Library" / "Application Support"
    else:  # Linux and other Unix: XDG state dir, as in the reference script
        state_home = os.environ.get("XDG_STATE_HOME")
        base = Path(state_home).expanduser() if state_home else Path.home() / ".local" / "state"
    return base / "ncell-free-100mb" / "state.json"


class AlreadyRunning(ClaimError):
    """Another run/instance holds the lock; caller may open it instead."""


class FileLock:
    """One run at a time: parallel runs would race refresh-token rotation.

    fcntl.flock on Unix, msvcrt.locking on Windows, and an O_EXCL pid
    lockfile as a last-resort fallback. Non-blocking: a second holder
    gets AlreadyRunning immediately instead of queueing.
    """

    def __init__(self, state_path, lock_path=None):
        self.lock_path = lock_path or state_path.with_suffix(state_path.suffix + ".lock")
        self.handle = None
        self._excl_path = None

    def acquire(self):
        self.lock_path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.handle = open(self.lock_path, "a+", encoding="utf-8")
        try:
            import fcntl

            fcntl.flock(self.handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            return self
        except ImportError:
            pass
        except OSError as exc:
            self.handle.close()
            self.handle = None
            raise AlreadyRunning("Another claim run is already in progress") from exc
        try:
            import msvcrt

            self.handle.seek(0)
            msvcrt.locking(self.handle.fileno(), msvcrt.LK_NBLCK, 1)
            return self
        except ImportError:
            pass
        except OSError as exc:
            self.handle.close()
            self.handle = None
            raise AlreadyRunning("Another claim run is already in progress") from exc
        # Last resort (no fcntl, no msvcrt): exclusive-create pid file.
        self._excl_path = self.lock_path.with_suffix(self.lock_path.suffix + ".pid")
        try:
            fd = os.open(self._excl_path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
        except FileExistsError as exc:
            self.handle.close()
            self.handle = None
            raise AlreadyRunning("Another claim run is already in progress") from exc
        os.write(fd, str(os.getpid()).encode())
        os.close(fd)
        return self

    def release(self):
        if self._excl_path is not None:
            try:
                os.unlink(self._excl_path)
            except OSError:
                pass
            self._excl_path = None
        if self.handle is not None:
            self.handle.close()  # closing releases flock/msvcrt locks
            self.handle = None

    def __enter__(self):
        return self.acquire()

    def __exit__(self, *exc_info):
        self.release()


# -+
# HTTP + request envelope (port of NcellClient / HttpClient)
# --------------------------------------------------------------------------

def request_header(msisdn, action, device_id=""):
    now = datetime.now(timezone.utc)
    timestamp = now.strftime("%Y-%m-%dT%H:%M:%S.") + f"{now.microsecond // 1000:03d}Z"
    header = {
        "requestId": str(uuid.uuid4()),
        "timestamp": timestamp,
        "channel": "sca",
        "deviceType": "android",
        "deviceModel": DEVICE_MODEL,
        "networkType": "WIFI",
        "clientip": "N/A",
        "action": action,
        "msisdn": msisdn,
        "location": "N/A",
        "primaryMsisdn": msisdn,
        "languageCode": "1",
        "appVersion": APP_VERSION,
    }
    if device_id:
        header["deviceId"] = device_id
    return header


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None  # surface 3xx as an error, like the app


_OPENER = urllib.request.build_opener(_NoRedirect)


def post_raw(path, body, token=None):
    request = urllib.request.Request(
        BASE_URL + path,
        data=json.dumps(body).encode("utf-8"),
        method="POST",
        headers={
            "Accept": "application/json",
            "Content-Type": "application/json; charset=utf-8",
            "User-Agent": "ncell-free-100mb-claim/1.0",
            **({"Authorization": f"Bearer {token}"} if token else {}),
        },
    )
    try:
        with _OPENER.open(request, timeout=25) as response:
            status, text = response.status, response.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as exc:
        status, text = exc.code, exc.read().decode("utf-8", "replace")
    except (TimeoutError, socket.timeout) as exc:
        raise NetworkError("Request timed out. Outcome unknown; check Active Packs before retrying.") from exc
    except urllib.error.URLError as exc:
        raise NetworkError(f"Could not reach Ncell servers: {exc.reason}") from exc
    if not text.strip():
        if 200 <= status <= 299:
            return status, {}
        raise ApiError(status, f"HTTP{status}")
    try:
        parsed = json.loads(text)
    except ValueError:
        raise ApiError(status, f"HTTP{status}") from None
    if isinstance(parsed, list):
        parsed = {"items": parsed}
    if not isinstance(parsed, dict):
        raise ApiError(status, f"HTTP{status}")
    return status, parsed


def build_api_error(status, payload):
    header = payload.get("responseHeader") if isinstance(payload, dict) else None
    header = header if isinstance(header, dict) else {}
    desc = str(header.get("responseDescDisplay") or "").strip()
    raw_code = header.get("responseCode")
    raw_code = "" if raw_code is None else str(raw_code).strip()
    if re.fullmatch(r"[A-Z]{2,8}\d{4}", desc):
        code = desc
    elif raw_code and len(raw_code) <= 32 and raw_code.isalnum():
        code = raw_code
    else:
        code = f"HTTP{status}"
    return ApiError(status, code, desc)


def post_checked(path, body, token=None, strict_200=True, allow_null_code=False):
    """strict_200 mirrors the app's post(); otherwise postAccepting()."""
    status, payload = post_raw(path, body, token)
    header = payload.get("responseHeader")
    header = header if isinstance(header, dict) else {}
    raw_code = header.get("responseCode")
    code = None if raw_code is None else str(raw_code)
    if strict_200:
        ok = code == "200"
    else:
        ok = code in ("200", "00", "0") or (allow_null_code and code is None)
    if not (200 <= status <= 299) or not ok:
        raise build_api_error(status, payload)
    return payload


# --------------------------------------------------------------------------
# Auth: OTP login + refresh with rotation persisted immediately
# --------------------------------------------------------------------------

def parse_expiry_ms(raw):
    if raw is None or isinstance(raw, bool):
        return 0
    number = to_float(raw)
    if number is not None and number > 0:
        return int(time.time() * 1000 + number * 1000)
    text = str(raw).strip()
    for fmt in ("%Y-%m-%dT%H:%M:%S.%fZ", "%Y-%m-%dT%H:%M:%SZ", "%Y-%m-%d %H:%M:%S"):
        try:
            parsed = datetime.strptime(text, fmt).replace(tzinfo=timezone.utc)
            return int(parsed.timestamp() * 1000)
        except ValueError:
            continue
    return 0


def apply_tokens(state, payload):
    body = None
    for key in ("validateOTPResponse", "refreshTokenResponse", "userAuthResponse"):
        if isinstance(payload.get(key), dict):
            body = payload[key]
            break
    if body is None:
        raise ClaimError("Login response had no token block; not saving anything")
    access = str(body.get("accessToken") or "").strip()
    if not access:
        raise ClaimError("Login response had no access token; not saving anything")
    state.access_token = access
    refresh = str(body.get("refreshToken") or "").strip()
    if refresh:
        state.refresh_token = refresh
    state.expires_at_ms = parse_expiry_ms(body.get("expiresIn"))
    state.save()  # persist rotation before any further call


ONE_SESSION_WARNING = (
    "Warning: Ncell allows one session per number; logging in here will "
    "log your phone app out (and logging back into the app kills this "
    "tool's tokens). Pick one: this tool OR the app."
)


def request_otp(state, raw_msisdn):
    """Step 1 of OTP login. Caller must show ONE_SESSION_WARNING first."""
    msisdn = normalize_msisdn(raw_msisdn)
    if state.msisdn != msisdn or not state.device_id:
        state.device_id = uuid.uuid4().hex[:16]
    state.msisdn = msisdn
    body = {
        "generateOTPRequest": {"msisdn": msisdn, "deviceId": state.device_id, "action": "LOGIN"},
        "requestHeader": request_header(msisdn, "LOGIN", state.device_id),
    }
    post_checked("/v1.0/user/otp/generate", body)
    return msisdn


def validate_otp(state, otp):
    """Step 2 of OTP login; persists tokens (0600) before returning."""
    otp = (otp or "").strip()
    if not (4 <= len(otp) <= 8 and otp.isdigit()):
        raise ClaimError("Enter a valid 6-digit OTP")
    if not state.msisdn or not state.device_id:
        raise LoginNeeded("Request an OTP first.")
    body = {
        "validateOTPRequest": {
            "msisdn": state.msisdn,
            "deviceId": state.device_id,
            "otpDetail": {"action": "LOGIN", "otp": otp},
        },
        "requestHeader": request_header(state.msisdn, "LOGIN", state.device_id),
    }
    payload = post_checked("/v1.0/user/otp/validate", body)
    state.last_claim_date = ""
    state.last_claim_code = ""
    apply_tokens(state, payload)
    return state.msisdn


def login_interactive(state):
    if not sys.stdin.isatty():
        raise LoginNeeded("No saved login. Run once interactively to do the OTP login.")
    print(ONE_SESSION_WARNING)
    default = f" [{state.msisdn}]" if state.msisdn else ""
    entered = input(f"Ncell number{default}: ").strip() or state.msisdn
    msisdn = request_otp(state, entered)
    otp = getpass.getpass(f"OTP sent to {mask_msisdn(msisdn)}: ")
    validate_otp(state, otp)
    print(f"Logged in as {mask_msisdn(msisdn)}; tokens saved to {state.path}")


def logout(state):
    """Delete saved tokens (keeps the number for prefill)."""
    state.access_token = ""
    state.refresh_token = ""
    state.expires_at_ms = 0
    state.save()


def delete_state(state):
    """Delete this account's saved tokens/state.

    With a multi-account store this removes just that account (the file
    is deleted when no accounts remain); standalone it deletes the file.
    """
    if state._store is not None:
        state._store.remove(state.msisdn)
    else:
        try:
            state.path.unlink()
        except FileNotFoundError:
            pass
    state.access_token = state.refresh_token = ""
    state.expires_at_ms = 0
    state.last_claim_date = state.last_claim_code = ""


def delete_history(state_path):
    """Delete the local claim-history file beside the state file."""
    try:
        history_path(state_path).unlink()
    except FileNotFoundError:
        pass


def logout_all(store, include_history=False):
    """Full logout: delete every account, token and the state file.

    History is kept unless include_history is True (callers confirm
    separately). Returns how many accounts were removed.
    """
    count = len(store.accounts)
    for account in store.accounts:
        account.access_token = account.refresh_token = ""
        account.expires_at_ms = 0
        account.last_claim_date = account.last_claim_code = ""
    store.accounts = []
    store.active_msisdn = ""
    store.save()  # no accounts -> state file deleted
    if include_history:
        delete_history(store.path)
    return count


def refresh(state):
    if not state.refresh_token:
        raise LoginNeeded("Session expired and no refresh token saved. Re-run with --login.")
    body = {
        "refreshTokenRequest": {"refreshToken": state.refresh_token},
        # The app really sends LOGOUT_ACTION here; keep parity with the fork.
        "requestHeader": request_header(state.msisdn, "LOGOUT_ACTION", state.device_id),
    }
    try:
        payload = post_checked("/v1.0/user/refresh/token", body)
    except ApiError as exc:
        if exc.code in SESSION_DEAD_CODES or (exc.status == 401 and exc.code in ACCESS_EXPIRED_CODES):
            raise LoginNeeded("Session is dead. Re-run with --login to do a fresh OTP login.") from exc
        raise
    apply_tokens(state, payload)


def authenticated(state, fn):
    """Run fn(state); refresh once and retry once on an expired-token 401."""
    if state.is_expired():
        refresh(state)
    try:
        return fn(state)
    except ApiError as exc:
        if exc.code in SESSION_DEAD_CODES:
            raise LoginNeeded("Session is dead. Re-run with --login to do a fresh OTP login.") from exc
        needs_refresh = exc.status == 401 and (exc.code in ACCESS_EXPIRED_CODES or exc.code == "HTTP401")
        if not needs_refresh:
            raise
        refresh(state)
        try:
            return fn(state)
        except ApiError as exc2:
            if exc2.code in SESSION_DEAD_CODES:
                raise LoginNeeded("Session is dead. Re-run with --login to do a fresh OTP login.") from exc2
            raise


# --------------------------------------------------------------------------
# Catalog fetch (port of AccountApi.fetchAllPlans + normalizeBestOffer)
# --------------------------------------------------------------------------

def best_offers(state):
    body = {
        "queryCampingDto": {
            "campaignStatus": "",
            "campaignType": "NA",
            "channel": "sca",
            "msisdn": state.msisdn,
            "sortCriteria": "price",
            "isDescending": False,
        },
        "requestHeader": request_header(state.msisdn, "CAMPAIGN", state.device_id),
    }
    payload = post_checked("/v1.0/campaignmgt/campaigns/query/v2", body, state.access_token)
    offers = payload.get("subscriberEligibleCampaigns")
    if not isinstance(offers, list):
        raise ClaimError("Best Offers response had no subscriberEligibleCampaigns list")
    return offers


def query_categories(state):
    body = {
        "requestHeader": request_header(state.msisdn, "SHOP", state.device_id),
        "roaming": False,
    }
    payload = post_checked("/v1.0/query/category", body, state.access_token)
    categories = payload.get("categoryList")
    if not isinstance(categories, list):
        raise ClaimError("Category response had no categoryList")
    return categories


def category_plans(state, category_id):
    body = {
        "languageCode": "1",
        "keyword": "",
        "pageableDto": {"pageNumber": 0, "pageSize": 100},
        "sortby": {"name": "price", "isDescending": False},
        "categoryId": category_id,
        "msisdn": state.msisdn,
        "requestHeader": request_header(state.msisdn, "SHOP", state.device_id),
    }
    payload = post_checked("/v1.0/product/category-plans", body, state.access_token)
    plans = payload.get("availablePackages")
    return plans if isinstance(plans, list) else []


def normalize_best_offer(campaign, code_to_id):
    params = []
    actions = campaign.get("actions")
    if isinstance(actions, dict) and isinstance(actions.get("params"), list):
        params = [p for p in actions["params"] if isinstance(p, dict)]
    sub_code = ""
    for param in params:
        if str_field(param, "name") == "optin_store_r_id":
            sub_code = str_field(param, "value")
            break
    if not sub_code and params:
        sub_code = str_field(params[0], "value")
    if not sub_code:
        sub_code = str_field(campaign, "subscriptionCode")
    offer_id = code_to_id.get(sub_code) or str_field(campaign, "offerId")
    raw_price = campaign.get("price")
    if isinstance(raw_price, (int, float)) and not isinstance(raw_price, bool):
        price = f"{float(raw_price):.2f}"
    else:
        price = "" if raw_price is None else str(raw_price).strip()
    validity = str_field(campaign, "resourceValidity") or (
        f"{str_field(campaign, 'validity')} {str_field(campaign, 'validityUom')}".strip()
    )
    name = str_field(campaign, "offerName") or str_field(campaign, "campaignName")
    desc = str_field(campaign, "description") or str_field(campaign, "subscriberOfferMessage")
    normalized = {
        "id": offer_id,
        "ncellName": name,
        "categoryName": "Best Offer",
        "displayInfo": {"displayName": name, "description": desc, "offerName": "Best Offer"},
        "productOfferingPrice": {"price": price, "priceUom": "NPR"},
        "techInfo": {"subscriptionCode": sub_code, "validity": validity, "validityUom": ""},
    }
    end_date = str_field(campaign, "campaignEndDate")
    if end_date:
        normalized["campaignEndDate"] = end_date
    daily_limit = to_int_like(campaign.get("dailyLimit"))
    if daily_limit > 0:
        normalized["dailyLimit"] = daily_limit
    return normalized


def fetch_all_plans(state):
    categories = query_categories(state)
    targets = []
    seen_cats = set()
    for cat in categories:
        if not isinstance(cat, dict):
            continue
        name = str_field(cat, "name")
        if name not in ("GSM_DATA", "GSM_VOICE", "GSM_SMS"):
            continue
        cat_id = parse_long_id(cat.get("id"))
        if cat_id is None or cat_id in seen_cats:
            continue
        seen_cats.add(cat_id)
        display = str_field(cat, "displayName") or name
        tag_id = cat_id
        tags = cat.get("tags") if isinstance(cat.get("tags"), list) else []
        for tag in tags:
            if isinstance(tag, dict) and str_field(tag, "name").lower() == "all packs":
                parsed = parse_long_id(tag.get("id"))
                if parsed is not None:
                    tag_id = parsed
                break
        targets.append((cat_id, tag_id, display))

    try:
        raw_best = best_offers(state)
    except Exception:
        raw_best = []  # the app also treats Best Offers as optional

    merged = []
    seen_ids = set()
    code_to_id = {}
    for cat_id, tag_id, display in targets:
        for pkg in category_plans(state, cat_id):
            if not isinstance(pkg, dict):
                continue
            pkg = dict(pkg)
            id_str = str_field(pkg, "id")
            if id_str:
                if id_str in seen_ids:
                    continue
                seen_ids.add(id_str)
            tech = pkg.get("techInfo") if isinstance(pkg.get("techInfo"), dict) else {}
            sub_code = str_field(tech, "subscriptionCode")
            if sub_code and id_str:
                code_to_id[sub_code] = id_str
            pkg["categoryId"] = tag_id
            pkg["categoryName"] = display
            merged.append(pkg)

    normalized_best = [
        normalize_best_offer(c, code_to_id) for c in raw_best if isinstance(c, dict)
    ]
    return {"bestOffers": normalized_best, "availablePackages": merged}


# --------------------------------------------------------------------------
# Matcher (exact port of PacksScreen.findFreeDailyDataPack)
# --------------------------------------------------------------------------

def pack_title(pkg):
    display = pkg.get("displayInfo") if isinstance(pkg.get("displayInfo"), dict) else None
    return str_field(display, "displayName") or str_field(pkg, "ncellName") or "Ncell Pack"


def pack_desc(pkg):
    display = pkg.get("displayInfo") if isinstance(pkg.get("displayInfo"), dict) else None
    text = re.sub(r"<[^>]*>", " ", str_field(display, "description"))
    return re.sub(r"\s+", " ", text).strip()


def subscription_code(pkg):
    tech = pkg.get("techInfo") if isinstance(pkg.get("techInfo"), dict) else None
    return str_field(tech, "subscriptionCode") or str_field(pkg, "subscriptionCode")


def explicit_price(pkg):
    """(present, raw value). Missing price must never read as Rs. 0."""
    offering = pkg.get("productOfferingPrice")
    if isinstance(offering, dict) and "price" in offering:
        return True, offering["price"]
    price_list = pkg.get("productOfferingPriceList")
    if isinstance(price_list, list) and price_list and isinstance(price_list[0], dict) \
            and "price" in price_list[0]:
        return True, price_list[0]["price"]
    return False, None


def _validity_ok(amount, unit):
    unit = unit.upper()
    if unit in ("DAY", "DAYS"):
        return amount == 1.0
    if unit in ("HOUR", "HOURS", "HR", "HRS"):
        return amount == 24.0
    return False


def is_exactly_one_day(pkg):
    tech = pkg.get("techInfo")
    if not isinstance(tech, dict):
        return False
    # Structured validity object: {"duration": 24, "unit": "hours"}
    # or {"value": 1, "unit": "days"}.
    raw_validity = tech.get("validity")
    if isinstance(raw_validity, dict):
        amount = to_float(str_field(raw_validity, "duration") or str_field(raw_validity, "value"))
        if amount is None:
            return False
        return _validity_ok(amount, str_field(raw_validity, "unit"))
    value, uom = str_field(tech, "validity"), str_field(tech, "validityUom")
    number = to_float(value)
    if number is not None:
        return _validity_ok(number, uom)
    match = re.fullmatch(r"(\d+(?:\.\d+)?)\s*([A-Za-z]+)", value.strip())
    if not match:
        return False
    return _validity_ok(float(match.group(1)), match.group(2))


def structured_data_mb(pkg):
    accounts = pkg.get("accounts")
    if not isinstance(accounts, list):
        return None
    for account in accounts:
        if not isinstance(account, dict):
            continue
        if "DATA" not in str_field(account, "accountType").upper():
            continue
        amount = to_float(str_field(account, "amount").replace(",", ""))
        if amount is None:
            continue
        uom = str_field(account, "amountUom").upper()
        if uom == "MB" or uom == "":
            return amount
        if uom == "GB":
            return amount * 1024.0
        if uom == "KB":
            return amount / 1024.0
        return None
    return None


def free_pack_score(pkg):
    present, price_raw = explicit_price(pkg)
    if not present or price_raw is None:
        return None
    price = to_float(price_raw)
    if price is None or price != 0.0:
        return None
    if not subscription_code(pkg) or pack_title(pkg) == "Ncell Pack":
        return None
    if not is_exactly_one_day(pkg):
        return None
    score = 0
    data_mb = structured_data_mb(pkg)
    if data_mb == 100.0:
        score += 4
    elif data_mb is None:
        # Text fallback: every explicit MB amount in title+description must
        # be exactly 100. A conflicting amount (e.g. title "Free 100MB
        # Daily", description "50MB") rejects the pack.
        text = f"{pack_title(pkg)}\n{pack_desc(pkg)}"
        amounts = re.findall(r"(?:^|\D)(\d+(?:\.\d+)?)\s*MB\b", text, re.IGNORECASE)
        if not amounts or any(float(a) != 100.0 for a in amounts):
            return None
        score += 2
    else:
        return None
    category = str_field(pkg, "categoryName")
    if "DATA" in category.upper() or category.lower() == "best offer":
        score += 1
    if category.upper() in ("VOICE", "SMS"):
        return None
    title = pack_title(pkg)
    if "free" in title.lower() or "daily" in title.lower():
        score += 1
    if to_int_like(pkg.get("dailyLimit")) == 1:
        score += 1
    return score


def find_free_pack(plans):
    """Returns (pack, score, tied). A tie returns pack=None, tied=True."""
    by_code = {}
    for key in ("availablePackages", "bestOffers"):
        entries = plans.get(key) if isinstance(plans, dict) else None
        if not isinstance(entries, list):
            continue
        for pkg in entries:
            if not isinstance(pkg, dict):
                continue
            score = free_pack_score(pkg)
            if score is None:
                continue
            code = subscription_code(pkg)
            if code not in by_code or score > by_code[code][1]:
                by_code[code] = (pkg, score)
    ranked = sorted(by_code.values(), key=lambda item: item[1], reverse=True)
    if not ranked:
        return None, None, False
    if len(ranked) > 1 and ranked[0][1] == ranked[1][1]:
        return None, ranked[0][1], True
    return ranked[0][0], ranked[0][1], False


# --------------------------------------------------------------------------
# Subscribe (port of AccountApi.subscribe)
# --------------------------------------------------------------------------

def subscribe_body(state, pack):
    code = subscription_code(pack)
    display = pack.get("displayInfo")
    if isinstance(display, list):
        display = display[0] if display and isinstance(display[0], dict) else None
    name = (
        str_field(pack, "ncellName")
        or str_field(pack, "productName")
        or str_field(display, "displayName")
    )
    present, price_raw = explicit_price(pack)
    price = "" if not present or price_raw is None else str(price_raw).strip()
    if not code or not name or not price:
        raise ClaimError("Matched pack is missing subscription code, name, or price; not claiming")
    if to_float(price) != 0.0:
        raise ClaimError(f"Matched pack price is {price!r}, not Rs. 0; not claiming")
    return {
        "productSubscriptionSummaryRequest": {
            "deviceId": state.device_id,
            "msisdn": state.msisdn,
            "subscriptionCode": code,
            "productName": name,
            "productPrice": price,
            "ncellProductName": name,
            "medium": "APP",
            "linkId": "0000000000000000",
            "termCode": 0,
            "useCoupon": False,
            "deeplinkClickId": "",
        },
        "requestHeader": request_header(state.msisdn, "SUBSCRIBE", state.device_id),
    }


def subscribe(state, pack):
    status, payload = post_raw(
        "/v1.0/billingmgt/product/subscribe", subscribe_body(state, pack), state.access_token
    )
    header = payload.get("responseHeader")
    header = header if isinstance(header, dict) else {}
    desc = str(header.get("responseDescDisplay") or "")
    summary = payload.get("productSubscriptionSummaryResponse")
    status_text = str(summary.get("status") or "") if isinstance(summary, dict) else ""
    if 200 <= status <= 299 and (desc == "BIL1000" or status_text.lower() == "success"):
        return payload
    raise build_api_error(status, payload)


def describe_pack(pack, score):
    tech = pack.get("techInfo") if isinstance(pack.get("techInfo"), dict) else {}
    raw_v = tech.get("validity")
    if isinstance(raw_v, dict):
        validity = f"{str_field(raw_v, 'duration') or str_field(raw_v, 'value')} {str_field(raw_v, 'unit')}".strip()
    else:
        validity = f"{str_field(tech, 'validity')} {str_field(tech, 'validityUom')}".strip()
    _, price_raw = explicit_price(pack)
    return (
        f"{pack_title(pack)!r} code={subscription_code(pack)} price={price_raw} "
        f"validity={validity!r} category={str_field(pack, 'categoryName')!r} score={score}"
    )


# --------------------------------------------------------------------------
# Multi-account store: one state file, per-account tokens/claimed-today.
# Legacy single-account files (flat object) load as one account and are
# rewritten in the multi-account shape on first save.
# --------------------------------------------------------------------------

def _atomic_write_json(path, payload):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        os.chmod(path.parent, 0o700)
    except OSError:
        pass
    fd, tmp_name = tempfile.mkstemp(dir=path.parent, prefix=".state-", suffix=".tmp")
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            json.dump(payload, handle)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_name, path)
        try:
            os.chmod(path, 0o600)
        except OSError:
            pass
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


class AccountStore:
    def __init__(self, path, accounts=None, active_msisdn=""):
        self.path = path
        self.accounts = accounts or []
        self.active_msisdn = active_msisdn
        for account in self.accounts:
            account.path = path
            account._store = self
        if self.accounts and not self.get(self.active_msisdn):
            self.active_msisdn = self.accounts[0].msisdn

    @classmethod
    def load(cls, path):
        if not path.exists():
            return cls(path)
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            raise ClaimError(f"State file is unreadable ({path}): {exc}") from exc
        if not isinstance(data, dict):
            raise ClaimError(f"State file is not a JSON object: {path}")
        if isinstance(data.get("accounts"), list):
            accounts = [
                State.from_dict(item, path)
                for item in data["accounts"]
                if isinstance(item, dict) and item.get("msisdn")
            ]
            return cls(path, accounts, str(data.get("activeMsisdn") or ""))
        if data.get("msisdn"):  # legacy single-account file
            return cls(path, [State.from_dict(data, path)], str(data["msisdn"]))
        return cls(path)

    def save(self):
        if not self.accounts:
            try:
                self.path.unlink()
            except FileNotFoundError:
                pass
            return
        _atomic_write_json(self.path, {
            "version": 2,
            "activeMsisdn": self.active_msisdn,
            "accounts": [a.to_dict() for a in self.accounts],
        })

    def get(self, msisdn):
        for account in self.accounts:
            if account.msisdn == msisdn:
                return account
        return None

    def active(self):
        return self.get(self.active_msisdn) or (self.accounts[0] if self.accounts else None)

    def ensure(self, msisdn, label=""):
        account = self.get(msisdn)
        if account is None:
            account = State(msisdn=msisdn, label=label, path=self.path, _store=self)
            self.accounts.append(account)
        elif label:
            account.label = label
        self.active_msisdn = msisdn
        return account

    def set_active(self, msisdn):
        if not self.get(msisdn):
            raise ClaimError(f"No saved account for {mask_msisdn(msisdn)}")
        self.active_msisdn = msisdn
        self.save()
        return self.active()

    def remove(self, msisdn):
        self.accounts = [a for a in self.accounts if a.msisdn != msisdn]
        if self.active_msisdn == msisdn:
            self.active_msisdn = self.accounts[0].msisdn if self.accounts else ""
        self.save()


# --------------------------------------------------------------------------
# Claim history: local append-only JSONL beside the state file.
# Nepal date/time, masked number, result, pack name. Never tokens/OTP.
# --------------------------------------------------------------------------

def history_path(state_path):
    return state_path.parent / "history.jsonl"


def append_history(state_path, account, result, pack_name=""):
    entry = {
        "time": nepal_now().strftime("%Y-%m-%d %H:%M:%S %z"),
        "date": nepal_today(),
        "number": mask_msisdn(account.msisdn) if account and account.msisdn else "***",
        "label": account.label if account else "",
        "result": result,
        "pack": pack_name or "",
    }
    path = history_path(state_path)
    try:
        path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        fd = os.open(path, os.O_CREAT | os.O_APPEND | os.O_WRONLY, 0o600)
        with os.fdopen(fd, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry, ensure_ascii=False) + "\n")
    except OSError:
        pass  # history must never break a claim
    return entry


def read_history(state_path, limit=100):
    path = history_path(state_path)
    if not path.exists():
        return []
    entries = []
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return []
    for line in lines[-limit:]:
        try:
            item = json.loads(line)
        except ValueError:
            continue
        if isinstance(item, dict):
            entries.append(item)
    return list(reversed(entries))  # newest first


# --------------------------------------------------------------------------
# Desktop notifications: best-effort, degrade silently, never block.
# --------------------------------------------------------------------------

def notify(title, body):
    try:
        system = platform.system()
        if system == "Linux":
            exe = shutil.which("notify-send")
            if exe:
                subprocess.Popen([exe, title, body],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        elif system == "Darwin":
            script = 'display notification "{}" with title "{}"'.format(
                body.replace("\\", "\\\\").replace('"', '\\"'),
                title.replace("\\", "\\\\").replace('"', '\\"'))
            subprocess.Popen(["osascript", "-e", script],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        elif system == "Windows":
            def esc(text):
                return (text.replace("&", "&amp;").replace("<", "&lt;")
                        .replace(">", "&gt;").replace("'", "''"))
            ps = (
                "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, "
                "ContentType = WindowsRuntime] > $null; "
                "$xml = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent("
                "[Windows.UI.Notifications.ToastTemplateType]::ToastText02); "
                "$texts = $xml.GetElementsByTagName('text'); "
                f"$texts.Item(0).AppendChild($xml.CreateTextNode('{esc(title)}')) > $null; "
                f"$texts.Item(1).AppendChild($xml.CreateTextNode('{esc(body)}')) > $null; "
                "$toast = [Windows.UI.Notifications.ToastNotification]::new($xml); "
                "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier("
                "'Ncell Free 100MB Claim').Show($toast)"
            )
            subprocess.Popen(
                ["powershell", "-NoProfile", "-NonInteractive", "-Command", ps],
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except Exception:
        pass


# --------------------------------------------------------------------------
# Claim orchestration shared by GUI/TUI. Caller holds FileLock.
# No auto-retry: one catalog fetch, at most one subscribe POST per call
# (plus the reference's single refresh-and-retry on an expired-token 401).
# --------------------------------------------------------------------------

WATCH_INTERVAL_SECONDS = 30 * 60


def check_and_claim(account, dry_run=False, force=False, notify_result=False):
    """Returns a result dict; raises ClaimError on login/network/API error.

    status: claimed | already_claimed | dry_run_match | not_found | tied
    """
    today = nepal_today()
    if not account or not account.logged_in:
        raise LoginNeeded("No saved login for this account. Log in with OTP first.")
    if not dry_run and not force and account.last_claim_date == today:
        append_history(account.path, account, "already_claimed")
        return {"status": "already_claimed", "msisdn": account.msisdn,
                "message": f"Already claimed today ({today}) for {account.display_name}."}
    try:
        plans = authenticated(account, fetch_all_plans)
        pack, score, tied = find_free_pack(plans)
        if pack is None:
            if tied:
                append_history(account.path, account, "tied")
                return {"status": "tied", "msisdn": account.msisdn,
                        "message": "Two different Rs. 0 / 1-day / 100MB packs tie; claiming nothing."}
            append_history(account.path, account, "not_found")
            return {"status": "not_found", "msisdn": account.msisdn,
                    "message": "Free 100MB pack is not in the catalog right now "
                               "(it usually appears later in the day)."}
        title = pack_title(pack)
        if dry_run:
            append_history(account.path, account, "dry_run_match", title)
            return {"status": "dry_run_match", "msisdn": account.msisdn, "pack": title,
                    "message": f"Dry run: matched {describe_pack(pack, score)}; not subscribing."}
        if free_pack_score(pack) is None:  # re-verify right before subscribing
            raise ClaimError("Matched pack no longer passes the Rs. 0 / 1-day / 100MB checks; not claiming")
        authenticated(account, lambda s: subscribe(s, pack))
    except ClaimError as exc:
        append_history(account.path, account, f"error: {exc}")
        if notify_result:
            notify("Ncell free 100MB claim failed", f"{account.display_name}: {exc}")
        raise
    account.last_claim_date = today
    account.last_claim_code = subscription_code(pack)
    account.save()
    append_history(account.path, account, "claimed", title)
    if notify_result:
        notify("Ncell free 100MB claimed", f"{title} for {account.display_name}")
    return {"status": "claimed", "msisdn": account.msisdn, "pack": title,
            "message": f"Claimed: {title} (100MB, Rs. 0) for {account.display_name} on {today}."}


def claim_all(store, dry_run=False, force=False, notify_result=False, on_result=None):
    """Claim for every account sequentially; one failure never stops the rest."""
    results = []
    for account in list(store.accounts):
        try:
            result = check_and_claim(account, dry_run=dry_run, force=force,
                                     notify_result=notify_result)
        except ClaimError as exc:
            result = {"status": "error", "msisdn": account.msisdn,
                      "message": f"{account.display_name}: {exc}"}
        result.setdefault("label", account.label)
        result["display"] = account.display_name
        results.append(result)
        if on_result:
            on_result(result)
    return results


def all_claimed_today(store):
    return bool(store.accounts) and all(
        a.last_claim_date == nepal_today() for a in store.accounts if a.logged_in
    ) and any(a.logged_in for a in store.accounts)


def watch_cycle(store, dry_run=False, force=False, notify_result=True, on_result=None):
    """One watch pass over all accounts. Returns True when every logged-in
    account has claimed today (watch can stop)."""
    if all_claimed_today(store):
        return True
    claim_all(store, dry_run=dry_run, force=force,
              notify_result=notify_result, on_result=on_result)
    return all_claimed_today(store)


def account_status(account):
    if account is None:
        return None
    return {
        "msisdn": account.msisdn,
        "masked": mask_msisdn(account.msisdn),
        "label": account.label,
        "display": account.display_name,
        "loggedIn": account.logged_in,
        "claimedToday": account.claimed_today(),
        "lastClaimDate": account.last_claim_date,
    }


# --------------------------------------------------------------------------
# Offline self-test: reference checks + shared matcher fixtures.
# --------------------------------------------------------------------------

def _fixtures_path():
    # PyInstaller bundle: fixtures added as shared/matcher-fixtures.json
    bundle = getattr(sys, "_MEIPASS", None)
    if bundle:
        candidate = Path(bundle) / "shared" / "matcher-fixtures.json"
        if candidate.exists():
            return candidate
    # python/claim_core.py -> ../shared/matcher-fixtures.json
    candidate = Path(__file__).resolve().parent.parent / "shared" / "matcher-fixtures.json"
    return candidate if candidate.exists() else None


def run_fixture_cases(path=None):
    """Returns (passed, failed_names). Raises if fixtures unreadable."""
    path = path or _fixtures_path()
    if path is None:
        return 0, ["fixtures-not-found"]
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    passed, failed = 0, []
    for case in data.get("cases", []):
        pack, _score, tied = find_free_pack(case.get("catalog") or {})
        code = subscription_code(pack) if pack else None
        expected = case.get("expected") or {}
        if code == expected.get("matchCode") and tied == bool(expected.get("tied")):
            passed += 1
        else:
            failed.append(case.get("name", "?"))
    return passed, failed


def self_test():
    def pack(code, price="0", validity="1", uom="DAY", data_mb="100",
              name="Daily Free 100MB", category="DATA & VOICE", description=""):
        pkg = {
            "ncellName": name,
            "categoryName": category,
            "displayInfo": {"displayName": name, "description": description},
            "techInfo": {"subscriptionCode": code, "validity": validity, "validityUom": uom},
        }
        if price is not None:
            pkg["productOfferingPrice"] = {"price": price}
        if data_mb is not None:
            pkg["accounts"] = [{"accountType": "DATA", "amount": data_mb, "amountUom": "MB"}]
        return pkg

    def plans(*packs):
        return {"availablePackages": list(packs)}

    checks = [
        find_free_pack(plans(pack("FREE100")))[0] is not None,
        free_pack_score(pack("FREE100", price=0)) is not None,
        find_free_pack(plans(pack("NOPRICE", price=None)))[0] is None,
        find_free_pack(plans(pack("BLANK", price="")))[0] is None,
        find_free_pack(plans(pack("PAID", price="10")))[0] is None,
        find_free_pack(plans(pack("WEEK", validity="7")))[0] is None,
        find_free_pack(plans(pack("BIG", data_mb="200")))[0] is None,
        find_free_pack(plans(pack("")))[0] is None,
        find_free_pack({"bestOffers": [pack(
            "BEST100", validity="1 DAY", uom="", data_mb=None,
            name="Daily Free Data", category="Best Offer",
            description="Get 100MB free data for today",
        )]})[0] is not None,
        find_free_pack(plans(pack(
            "TEXT1000", data_mb=None, name="Daily Data", description="1000MB for a day",
        )))[0] is None,
        # Structured validity object must match.
        find_free_pack(plans(pack(
            "STRUCT24", data_mb=None, name="Free Data", description="100MB",
            validity={"duration": 24, "unit": "hours"}, uom="",
        )))[0] is not None,
        # Conflicting MB amount must not match.
        find_free_pack(plans(pack(
            "CONFLICT", data_mb=None, name="Free 100MB Daily", description="50MB",
        )))[0] is None,
        find_free_pack({
            "availablePackages": [pack("FREE100")],
            "bestOffers": [pack("FREE100")],
        })[0] is not None,
        find_free_pack(plans(pack("A100"), pack("B100")))[2] is True,
        normalize_msisdn("+977 980-0000000") == "9800000000",
        len(nepal_today()) == 10,
    ]
    # Subscribe body: exact fields, price stays the catalog's "0".
    state = State(msisdn="9800000000", device_id="0123456789abcdef")
    body = subscribe_body(state, pack("FREE100"))
    summary = body["productSubscriptionSummaryRequest"]
    checks += [
        summary["subscriptionCode"] == "FREE100",
        summary["productPrice"] == "0",
        summary["medium"] == "APP" and summary["linkId"] == "0" * 16,
        summary["termCode"] == 0 and summary["useCoupon"] is False,
        body["requestHeader"]["action"] == "SUBSCRIBE",
        body["requestHeader"]["appVersion"] == APP_VERSION,
    ]
    try:
        subscribe_body(state, pack("PAID", price="10"))
        checks.append(False)
    except ClaimError:
        checks.append(True)

    fixture_passed, fixture_failed = run_fixture_cases()
    if not all(checks) or fixture_failed:
        failed = [i for i, ok in enumerate(checks) if not ok]
        print(f"Self-test FAILED: checks {failed}, fixtures {fixture_failed}",
              file=sys.stderr)
        return 1
    print(f"Self-test passed ({len(checks)} checks + {fixture_passed} shared "
          "fixtures, offline, no network)")
    return 0


if __name__ == "__main__":
    sys.exit(self_test())
