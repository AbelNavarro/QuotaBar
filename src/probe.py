"""Run in the selected WSL user context. Never send provider payloads to the host."""
import base64
import datetime
import http.client
import json
import os
from pathlib import Path
import subprocess
import sys
import time

LIMIT = 1024 * 1024


class Failure(Exception):
    pass


def read_json(stream):
    raw = stream.read(LIMIT + 1)
    if len(raw) > LIMIT:
        raise Failure("too_large")
    return json.loads(raw)


def get(host, path, token, headers):
    if not isinstance(token, str) or not token or not token.isprintable():
        raise Failure("missing_token")
    conn = http.client.HTTPSConnection(host, timeout=12)
    try:
        conn.request("GET", path, headers={"Authorization": "Bearer " + token, **headers})
        response = conn.getresponse()
        if response.status != 200:
            raise Failure({401: "auth", 403: "forbidden", 429: "limited"}.get(
                response.status, "http_error"))
        return read_json(response)
    finally:
        conn.close()


def window(value, reset, scale=1, used=True):
    if value is None:
        return None
    if type(value) not in (int, float) or not 0 <= value <= scale:
        raise Failure("schema")
    if isinstance(reset, str):
        stamp = datetime.datetime.fromisoformat(reset.replace("Z", "+00:00"))
        if stamp.tzinfo is None:
            raise Failure("schema")
        reset = int(stamp.timestamp())
    if reset is not None and (type(reset) is not int or reset < 0):
        raise Failure("schema")
    ratio = value / scale
    return {"remaining": round(100 * (1 - ratio if used else ratio), 2), "reset": reset}


def claude(root):
    with (root / ".credentials.json").open("rb") as f:
        auth = read_json(f)["claudeAiOauth"]
    if auth.get("expiresAt") and auth["expiresAt"] <= time.time() * 1000:
        raise Failure("expired")
    data = get("api.anthropic.com", "/api/oauth/usage", auth["accessToken"],
               {"anthropic-beta": "oauth-2025-04-20"})
    result = {}
    for key in ("five_hour", "seven_day"):
        entry = data.get(key) or {}
        result[key] = window(entry.get("utilization"), entry.get("resets_at"), 100)
    return result


def check_store(config):
    try:
        import tomllib
    except ImportError:
        # Older WSL images may lack TOML support. Only accept the default
        # when neither a store setting nor a Unicode-escaped key is possible.
        text = config.read_text(encoding="utf-8")
        if "cli_auth_credentials_store" in text or "\\u" in text or "\\U" in text:
            raise Failure("python_version")
        return
    with config.open("rb") as f:
        if tomllib.load(f).get("cli_auth_credentials_store", "file") != "file":
            raise Failure("store")


def rejected_token_status(token):
    # Only explain an existing 401. Never trust unverified claims for access or identity.
    try:
        _, payload, _ = token.split(".")
        expiry = json.loads(base64.urlsafe_b64decode(payload + "==="))["exp"]
        if type(expiry) is int and expiry <= time.time():
            return "expired"
    except (ValueError, KeyError, TypeError):
        pass
    return "auth"


def codex(root):
    config = root / "config.toml"
    if config.exists():
        check_store(config)
    with (root / "auth.json").open("rb") as f:
        auth = read_json(f)
    if auth.get("auth_mode", "chatgpt") != "chatgpt":
        raise Failure("store")
    tokens = auth.get("tokens") or {}
    account = tokens.get("account_id")
    if not isinstance(account, str) or not account or not account.isprintable():
        raise Failure("missing_account")
    token = tokens.get("access_token")
    try:
        data = get("chatgpt.com", "/backend-api/wham/usage", token,
                   {"ChatGPT-Account-Id": account, "User-Agent": "codex-cli"})
    except Failure as exc:
        if str(exc) == "auth":
            raise Failure(rejected_token_status(token)) from None
        raise
    if data.get("account_id") != account:
        raise Failure("identity")
    result = {}
    for key in ("primary_window", "secondary_window"):
        entry = data["rate_limit"].get(key) or {}
        period = {18000: "five_hour", 604800: "seven_day"}.get(entry.get("limit_window_seconds"))
        if period:
            result[period] = window(entry.get("used_percent"), entry.get("reset_at"), 100)
    return result


def parse_agy(data, group):
    if data.get("status") != "SUCCESS" or data["command"]["name"] != "usage":
        raise Failure("schema")
    for item in data["command"]["data"]["groups"]:
        if item.get("displayName", item.get("name")) != group:
            continue
        result = {}
        for bucket in item.get("buckets") or []:
            period = {"5h": "five_hour", "weekly": "seven_day"}.get(bucket.get("window"))
            if period:
                result[period] = window(
                    bucket.get("remainingFraction", bucket.get("remaining_fraction")),
                    bucket.get("resetTime", bucket.get("reset_time")), used=False)
        return result
    raise Failure("group")


def agy(binary, group):
    if not binary.is_absolute() or binary.name != "agy" or not binary.is_file():
        raise Failure("missing")
    with subprocess.Popen([str(binary), "usage", "--json"], cwd="/", stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          env={**os.environ, "AGY_CLI_DISABLE_AUTO_UPDATE": "true"}) as child:
        try:
            raw = child.stdout.read(LIMIT + 1)
            if len(raw) > LIMIT:
                raise Failure("too_large")
            if child.wait(timeout=3):
                raise Failure("cli_error")
            return parse_agy(json.loads(raw), group)
        finally:
            if child.poll() is None:
                child.kill()


def run(provider, location, group):
    try:
        root = Path(location).expanduser()
        if not root.is_absolute():
            raise Failure("missing")
        if provider == "agy":
            result = agy(root, group)
        else:
            result = {"claude": claude, "codex": codex}[provider](root)
        return result if any(result.values()) else {"error": "no_windows"}
    except Failure as exc:
        return {"error": str(exc)}
    except FileNotFoundError:
        return {"error": "missing"}
    except ImportError:
        return {"error": "python_version"}
    except (OSError, http.client.HTTPException):
        return {"error": "io"}
    except Exception:
        return {"error": "schema"}


if __name__ == "__main__":
    print(json.dumps(run(*sys.argv[1:])))
