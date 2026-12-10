"""Exercise the installation-token broker against a loopback GitHub substitute.

Uses a throwaway RSA key and a stand-in controller. Nothing contacts GitHub.
"""
import base64
import json
import os
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

BROKER = Path(__file__).resolve().with_name("delivery-broker.sh")
APP_ID = "6052093"
INSTALLATION_ID = "188863548"
TOKEN = "ghs_" + "t" * 36
PERMISSIONS = {"contents": "write", "statuses": "write", "pull_requests": "read",
               "actions": "read", "administration": "read", "metadata": "read"}

# Records its environment, then sleeps or exits as the test asks.
FAKE_CONTROLLER = """\
import json, os, sys, time
out = os.environ["BROKER_TEST_OUT"]
with open(out + ".tmp", "w") as f:
    json.dump({"argv": sys.argv[1:], "GH_TOKEN": os.environ.get("GH_TOKEN"),
               "GITHUB_TOKEN": os.environ.get("GITHUB_TOKEN"), "pid": os.getpid()}, f)
os.replace(out + ".tmp", out)
if os.environ.get("BROKER_TEST_GH_CALL"):
    # Like the real controller blocked in subprocess.run(["gh", ...]): a child that is
    # still mid-request when the controller is stopped, and records when it finished.
    import subprocess
    done = os.environ["BROKER_TEST_GH_CALL"]
    subprocess.run([sys.executable, "-c",
                    "import os, sys, time; open(sys.argv[1] + '.started', 'w').close(); "
                    "time.sleep(1.5); open(sys.argv[1], 'w').write(str(os.getpid()))", done])
if os.environ.get("BROKER_TEST_SLEEP"):
    time.sleep(60)
sys.exit(int(os.environ.get("BROKER_TEST_EXIT", "0")))
"""


def b64url_decode(part):
    return base64.urlsafe_b64decode(part + "=" * (-len(part) % 4))


class Stub(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.calls.append(("POST", self.path, self.headers.get("Authorization"), body))
        response = self.server.token_response()
        self.send_response(201)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(response).encode())

    def do_DELETE(self):
        self.server.calls.append(("DELETE", self.path, self.headers.get("Authorization"), b""))
        self.server.on_delete()
        self.send_response(204)
        self.end_headers()


@unittest.skipIf(os.name == "nt", "the broker runs on one POSIX host")
@unittest.skipUnless(all(shutil.which(t) for t in ("bash", "openssl", "curl", "jq")),
                     "broker tools unavailable")
class BrokerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dir = Path(tempfile.mkdtemp())
        cls.key = cls.dir / "key.pem"
        cls.pub = cls.dir / "pub.pem"
        subprocess.run(["openssl", "genrsa", "-out", str(cls.key), "2048"],
                       check=True, capture_output=True)
        subprocess.run(["openssl", "rsa", "-in", str(cls.key), "-pubout", "-out", str(cls.pub)],
                       check=True, capture_output=True)
        source = cls.dir / "source" / "scripts"
        source.mkdir(parents=True)
        (source / "delivery_controller.py").write_text(FAKE_CONTROLLER)
        cls.source = source.parent

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.dir)

    def setUp(self):
        os.chmod(self.key, 0o600)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Stub)
        self.server.calls = []
        self.response = {"token": TOKEN, "expires_at": "2099-01-01T00:00:00Z",
                         "permissions": dict(PERMISSIONS),
                         "repositories": [{"full_name": "OpenCoven/psyche"}]}
        self.server.token_response = lambda: self.response
        self.server.on_delete = lambda: None
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.out = self.dir / "controller.json"
        self.out.unlink(missing_ok=True)
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def env(self, **extra):
        env = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"),
               "TMPDIR": self.tmp.name, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1",
               "PSYCHE_DELIVERY_KEY": str(self.key), "PSYCHE_DELIVERY_SOURCE": str(self.source),
               "PSYCHE_DELIVERY_APP_ID": APP_ID, "PSYCHE_DELIVERY_INSTALLATION_ID": INSTALLATION_ID,
               "PSYCHE_BROKER_API": f"http://127.0.0.1:{self.server.server_port}",
               "BROKER_TEST_OUT": str(self.out), "GITHUB_TOKEN": "ghp_planted"}
        env.update(extra)
        return env

    def run_broker(self, *args, **extra):
        return subprocess.run(["bash", str(BROKER), *args], env=self.env(**extra),
                              capture_output=True, text=True, timeout=60)

    def methods(self):
        return [call[0] for call in self.server.calls]

    def assert_clean(self):
        self.assertEqual(list(Path(self.tmp.name).iterdir()), [])

    def test_mints_runs_and_revokes(self):
        result = self.run_broker("transfer", "--number", "7", "--head", "a" * 40)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.methods(), ["POST", "DELETE"])
        _, path, auth, body = self.server.calls[0]
        self.assertEqual(path, f"/app/installations/{INSTALLATION_ID}/access_tokens")
        self.assertEqual(json.loads(body), {"repositories": ["psyche"]})
        header, payload, sig = auth.removeprefix("Bearer ").split(".")
        claims = json.loads(b64url_decode(payload))
        self.assertEqual(json.loads(b64url_decode(header))["alg"], "RS256")
        self.assertEqual(claims["iss"], APP_ID)
        self.assertLessEqual(claims["exp"] - claims["iat"], 600)
        self.assertLessEqual(claims["iat"], time.time())
        signed = self.dir / "signed"
        signature = self.dir / "sig"
        signed.write_bytes(f"{header}.{payload}".encode())
        signature.write_bytes(b64url_decode(sig))
        subprocess.run(["openssl", "dgst", "-sha256", "-verify", str(self.pub),
                        "-signature", str(signature), str(signed)], check=True, capture_output=True)
        self.assertEqual(self.server.calls[1][1:3], ("/installation/token", "token " + TOKEN))
        seen = json.loads(self.out.read_text())
        self.assertEqual(seen["argv"], ["transfer", "--number", "7", "--head", "a" * 40])
        self.assertEqual(seen["GH_TOKEN"], TOKEN)
        self.assertIsNone(seen["GITHUB_TOKEN"])
        self.assertNotIn(TOKEN, result.stderr + result.stdout)
        self.assert_clean()

    def test_controller_failure_still_revokes(self):
        result = self.run_broker("recover", BROKER_TEST_EXIT="3")
        self.assertEqual(result.returncode, 3)
        self.assertEqual(self.methods(), ["POST", "DELETE"])
        self.assert_clean()

    def refused(self, result):
        self.assertEqual(result.returncode, 70, result.stderr)
        self.assertFalse(self.out.exists())
        self.assert_clean()

    def test_refuses_wider_repository_scope(self):
        self.response["repositories"].append({"full_name": "OpenCoven/coven"})
        self.refused(self.run_broker("recover"))
        self.assertEqual(self.methods(), ["POST", "DELETE"])

    def test_refuses_extra_or_missing_permission(self):
        for change in ({"issues": "write"}, {"statuses": None}, {"contents": "read"}):
            with self.subTest(change=change):
                self.server.calls.clear()
                perms = {k: v for k, v in {**PERMISSIONS, **change}.items() if v}
                self.response["permissions"] = perms
                self.refused(self.run_broker("recover"))
                self.assertEqual(self.methods(), ["POST", "DELETE"])

    def test_refuses_non_installation_token(self):
        self.response["token"] = "ghp_" + "x" * 36
        self.refused(self.run_broker("recover"))
        self.assertEqual(self.methods(), ["POST"])

    def test_refuses_exposed_key_before_any_request(self):
        os.chmod(self.key, 0o644)
        self.refused(self.run_broker("recover"))
        self.assertEqual(self.methods(), [])

    def test_refuses_remote_api_override_and_actions_app(self):
        port = self.server.server_port
        for extra in ({"PSYCHE_BROKER_API": "https://example.com"},
                      # Values that start like the loopback stub but are not exactly
                      # http://127.0.0.1:<port>. The first uses userinfo to send the request
                      # to this stub, so a guard that lets it through shows up as a recorded
                      # request rather than a later network error. Two have a real host
                      # elsewhere; one adds a path to the stub's own address. The last
                      # imitates api.github.com instead.
                      {"PSYCHE_BROKER_API": f"http://127.0.0.1:1@127.0.0.1:{port}"},
                      {"PSYCHE_BROKER_API": "http://127.0.0.1:1@example.com"},
                      {"PSYCHE_BROKER_API": "http://127.0.0.1:443.example.com"},
                      {"PSYCHE_BROKER_API": f"http://127.0.0.1:{port}/x"},
                      {"PSYCHE_BROKER_API": "https://api.github.com.example.com"},
                      {"PSYCHE_DELIVERY_APP_ID": "15368"},
                      {"PSYCHE_DELIVERY_INSTALLATION_ID": "x"}):
            with self.subTest(extra=extra):
                result = self.run_broker("recover", **extra)
                self.refused(result)
                self.assertEqual(self.methods(), [])
                if "PSYCHE_BROKER_API" in extra:
                    self.assertIn("PSYCHE_BROKER_API must be", result.stderr)

    def test_termination_stops_controller_before_revoking(self):
        for sig, code in ((signal.SIGTERM, 143), (signal.SIGINT, 130)):
            with self.subTest(sig=sig):
                self.server.calls.clear()
                self.out.unlink(missing_ok=True)
                broker = subprocess.Popen(["bash", str(BROKER), "recover"],
                                          env=self.env(BROKER_TEST_SLEEP="1"),
                                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                deadline = time.time() + 30
                while not self.out.exists() and time.time() < deadline:
                    time.sleep(0.05)
                child = json.loads(self.out.read_text())["pid"]
                broker.send_signal(sig)
                self.assertEqual(broker.wait(timeout=30), code)
                broker.stdout.close()
                broker.stderr.close()
                with self.assertRaises(ProcessLookupError):
                    os.kill(child, 0)
                self.assertEqual(self.methods(), ["POST", "DELETE"])
                self.assert_clean()

    def test_termination_waits_for_in_flight_gh_call_before_revoking(self):
        done = self.dir / "gh-call-done"
        started = Path(str(done) + ".started")
        for sig, code in ((signal.SIGTERM, 143), (signal.SIGINT, 130)):
            with self.subTest(sig=sig):
                self.server.calls.clear()
                done.unlink(missing_ok=True)
                started.unlink(missing_ok=True)
                seen = []
                self.server.on_delete = lambda: seen.append(done.exists())
                broker = subprocess.Popen(["bash", str(BROKER), "merge"],
                                          env=self.env(BROKER_TEST_GH_CALL=str(done)),
                                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                deadline = time.time() + 30
                while not started.exists() and time.time() < deadline:
                    time.sleep(0.02)
                broker.send_signal(sig)
                self.assertEqual(broker.wait(timeout=30), code)
                broker.stdout.close()
                broker.stderr.close()
                self.assertEqual(self.methods(), ["POST", "DELETE"])
                # The in-flight call had finished when the token was revoked.
                self.assertEqual(seen, [True])
                self.assert_clean()
        done.unlink(missing_ok=True)
        started.unlink(missing_ok=True)

    def test_broker_mode_is_executable(self):
        self.assertTrue(BROKER.stat().st_mode & stat.S_IXUSR)


if __name__ == "__main__":
    unittest.main(verbosity=2)
