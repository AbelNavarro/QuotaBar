import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
import probe


class ProbeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_claude_isolation(self):
        with patch.object(probe, "get", return_value={"five_hour": {"utilization": 20}}) as get:
            for i, token in enumerate(("fake-a", "fake-b")):
                root = self.root / str(i)
                root.mkdir()
                auth = {"claudeAiOauth": {"accessToken": token}}
                (root / ".credentials.json").write_text(json.dumps(auth))
                reading = probe.claude(root)
                self.assertEqual(get.call_args.args[2], token)
                self.assertEqual(reading["five_hour"]["remaining"], 80)
                self.assertIsNone(reading["seven_day"])
                self.assertNotIn(token, repr(reading))

    def test_expired_no_request(self):
        (self.root / ".credentials.json").write_text('{"claudeAiOauth":{"expiresAt":1}}')
        with patch.object(probe, "get") as get:
            self.assertEqual(probe.run("claude", str(self.root), ""), {"error":"expired"})
            get.assert_not_called()

    def test_codex_identity_and_periods(self):
        (self.root / "auth.json").write_text('{"tokens":{"account_id":"a","access_token":"fake"}}')
        payload = {"account_id": "b", "rate_limit": {
            "primary_window": {"limit_window_seconds":604800, "used_percent":0},
            "secondary_window": {"limit_window_seconds":18000, "used_percent":100}}}
        with patch.object(probe, "get", return_value=payload):
            self.assertEqual(probe.run("codex", str(self.root), ""), {"error":"identity"})
            payload["account_id"] = "a"
            result = probe.codex(self.root)
            self.assertEqual(result["seven_day"]["remaining"], 100)
            self.assertEqual(result["five_hour"]["remaining"], 0)

    def test_missing_codex_fields_never_send_a_request(self):
        for tokens, error in (({}, "missing_account"), ({"account_id":"a"}, "missing_token")):
            (self.root / "auth.json").write_text(json.dumps({"tokens":tokens}))
            with patch.object(probe.http.client, "HTTPSConnection") as conn:
                self.assertEqual(probe.run("codex", str(self.root), ""), {"error":error})
                conn.assert_not_called()

    def test_codex_401_no_refresh(self):
        for token, status in (("x.eyJleHAiOjF9.y", "expired"), ("opaque", "auth")):
            data = {"tokens":{"account_id":"a", "access_token":token}}
            (self.root / "auth.json").write_text(json.dumps(data))
            with patch.object(probe, "get", side_effect=probe.Failure("auth")) as get:
                self.assertEqual(probe.run("codex", str(self.root), ""), {"error":status})
                get.assert_called_once()

    def test_no_keyring_fallback(self):
        (self.root / "config.toml").write_text('cli_auth_credentials_store = "keyring"')
        with patch.object(probe, "get") as get:
            result = probe.run("codex", str(self.root), "")
            self.assertIn(result["error"], ("store", "python_version"))
            get.assert_not_called()

    def test_agy_group(self):
        group = {"name":"A", "buckets":[{"window":"5h", "remaining_fraction":0.55,
                 "reset_time":"2030-01-01T00:00:00Z"}, {"window":"weekly"}]}
        payload = {"status":"SUCCESS","command":{"name":"usage","data":{"groups":[group]}}}
        with self.assertRaises(probe.Failure):
            probe.parse_agy(payload, "B")
        data = probe.parse_agy(payload, "A")
        self.assertEqual(data["five_hour"], {"remaining":55, "reset":1893456000})
        self.assertIsNone(data["seven_day"])

    def test_bad_values(self):
        for value in (True, -1, 101, float("nan")):
            with self.assertRaises(probe.Failure):
                probe.window(value, None, 100)

    def test_no_error_details(self):
        with patch.object(probe, "claude", side_effect=ValueError("private")):
            self.assertEqual(probe.run("claude", str(self.root), ""), {"error":"schema"})
