"""Qualify the owner-local paired candidate binaries on macOS or Linux."""

import argparse
from contextlib import closing, contextmanager
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import socket
import sqlite3
import stat
import subprocess
import tempfile
import time

PROFILE = "coven.psyche.invocation.v1"
TEXT = "Public digest qualification input."
KEY = "psyche:restart:one"


def require(test, reason):
    if not test:
        raise RuntimeError(reason)


def invoke(args, *, env=None, cwd=None, stdin=None):
    try:
        return subprocess.check_output(
            args, env=env, cwd=cwd, input=stdin, stderr=subprocess.PIPE, timeout=60
        )
    except subprocess.CalledProcessError as failure:
        raise RuntimeError(f"{Path(args[0]).name} exited with {failure.returncode}") from failure
    except subprocess.TimeoutExpired as failure:
        raise RuntimeError(f"{Path(args[0]).name} timed out") from failure


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_private(path, content):
    path.write_text(content)
    path.chmod(0o600)


def command(op, **fields):
    return dict(action=f"coven.automations.psyche.{op}.v1", profile=PROFILE, **fields)


def write_config(path, data, socket_path, pin, *, allow_fresh):
    key_fields = [f"{key} = {json.dumps(value)}" for key, value in pin.items() if value is not None]
    lines = [
        'schema_version = "psyche.config.v1"',
        "data_dir = " + json.dumps(str(data)),
        "[coven]",
        "socket = " + json.dumps(str(socket_path)),
        'required_api_version = "coven.daemon.v1"',
        '[extensions."psyche.automation.v1"]',
        "allowFresh = " + ("true" if allow_fresh else "false"),
        '[[extensions."psyche.automation.v1".pins]]',
        *key_fields,
    ]
    write_private(path, "\n".join(lines) + "\n")


def save_receipt(home, target, receipt):
    # Copy only public verification material and the two local evidence stores.
    # The producer home also contains signing keys and must never be retained.
    data = target / "data"
    data.mkdir(mode=0o700)
    for name in ("automation.sqlite3", "automation-host.sqlite3"):
        original = (home.data / name).as_uri() + "?mode=ro"
        with (
            closing(sqlite3.connect(original, uri=True)) as reader,
            closing(sqlite3.connect(data / name)) as writer,
        ):
            reader.backup(writer)
        (data / name).chmod(0o600)
    config = target / "verify.toml"
    path = target / "receipt.json"
    write_private(path, json.dumps(receipt, sort_keys=True, separators=(",", ":")) + "\n")
    write_private(
        target / "producer-public-pin.json", json.dumps(home.public_pin, sort_keys=True) + "\n"
    )
    write_config(config, data, target / "offline.sock", home.public_pin, allow_fresh=False)
    result = json.loads(
        invoke(
            [home.psyche, "--config", config, "automation", "verify", "--receipt", path],
            env=home.env,
            cwd=target,
        )
    )
    require(
        result.get("status") == "verified" and result.get("result") == receipt["result"],
        "retained backup failed verification",
    )
    return digest(path)


class Home:
    def __init__(self, root, coven, psyche):
        self.root = root
        self.coven, self.psyche = coven, psyche
        self.home, self.user = root / "coven", root / "home"
        self.project, self.data = root / "project", root / "data"
        self.bridge = self.home / "psyche-bridge"
        for path in (self.home, self.user, self.project, self.data, self.bridge):
            path.mkdir(mode=0o700)
        self.project_stat = self.project.stat()
        self.env = {"HOME": str(self.user), "COVEN_HOME": str(self.home), "PATH": "/usr/bin:/bin"}
        self.cfg = self.bridge / "config.toml"
        self.sock = self.home / "coven.sock"
        self.dispatch = command("dispatch", automationId="digest", expectedRevision=1, adoptionKey=KEY)
        self.lookup = command("lookup", adoptionKey=KEY)

    def daemon(self, op):
        invoke([self.coven, "daemon", op], env=self.env, cwd=self.root)
        if op != "stop":
            info = self.sock.stat()
            require(
                stat.S_ISSOCK(info.st_mode)
                and info.st_uid == os.getuid()
                and stat.S_IMODE(info.st_mode) == 0o600,
                "daemon socket ownership or permissions differ",
            )
            record = json.loads((self.home / "daemon.json").read_bytes())
            require(
                Path(record["socket"]).resolve() == self.sock.resolve(),
                "daemon reported another endpoint",
            )
            return record["pid"]

    @contextmanager
    def running(self):
        try:
            yield self.daemon("start")
        except BaseException as failure:
            try:
                if self.sock.exists() or (self.home / "daemon.json").exists():
                    self.daemon("stop")
            except Exception as stop_error:
                raise failure from stop_error
            raise
        else:
            if self.sock.exists():
                self.daemon("stop")

    def action_response(self, payload):
        body = invoke(
            [
                "curl",
                "--disable",
                "--silent",
                "--show-error",
                "--max-time",
                "45",
                "--noproxy",
                "*",
                "--unix-socket",
                self.sock,
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                "@-",
                "--write-out",
                "\n%{http_code}",
                "http://localhost/api/v1/actions",
            ],
            env=self.env,
            cwd=self.root,
            stdin=json.dumps(payload).encode(),
        )
        data, status = body.rsplit(b"\n", 1)
        return int(status), json.loads(data)

    def action(self, payload, expected=200):
        status, reply = self.action_response(payload)
        if status != expected:
            err = reply.get("error") or reply.get("reason") or {}
            if not isinstance(err, dict):
                err = {"message": str(err)[:160]}
            raise RuntimeError(
                f"{payload['action']} expected {expected}, received {int(status)} {err.get('code')} {err.get('message')}"
            )
        return reply["result"] if expected == 200 else (reply.get("error") or reply["reason"])["code"]

    def operator(self, *args, expected=0, config=None):
        response = subprocess.run(
            [self.psyche, "--config", config or self.cfg, "automation", *args],
            env=self.env,
            cwd=self.root,
            capture_output=True,
            timeout=45,
        )
        body = json.loads(response.stdout)
        require(
            response.returncode == expected,
            f"consumer {args[0]} returned {response.returncode} {body.get('status')}",
        )
        return body

    def count(self):
        value = self.operator("host-count")
        require(value.get("status") == "observed", "host observation unavailable")
        return value["count"]

    def setup(self):
        # All familiar declarations, keys, homes and grants are disposable.
        key = self.user / "principal"
        invoke(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key], env=self.env, cwd=self.root)
        fingerprint = (
            invoke(["ssh-keygen", "-lf", str(key) + ".pub"], env=self.env, cwd=self.root)
            .decode()
            .split()[1]
        )
        write_private(
            self.home / "familiars.toml",
            '[[familiar]]\nid = "sage"\ndisplay_name = "Sage"\nrole = "Research"\ndescription = "Disposable qualification familiar."\npronouns = "they/them"\n',
        )
        fam = self.home / "familiars" / "sage"
        fam.mkdir(mode=0o700, parents=True)
        write_private(fam / "IDENTITY.md", "# IDENTITY.md - Sage\n- **Name:** Sage\n")
        write_private(fam / "SOUL.md", "# SOUL\nRead-only qualification familiar.\n")
        write_private(
            fam / "ward.toml",
            f'principal_key_fingerprint = "{fingerprint}"\nprotected_surface = ["SOUL.md"]\n\n[[surface]]\npath = "SOUL.md"\ntier = 0\n',
        )
        write_private(self.project / "psyche-input.txt", TEXT)
        write_private(
            self.bridge / "integration.json",
            json.dumps(dict(executable=str(self.psyche), executableSha256=digest(self.psyche))),
        )

    def enroll_project(self):
        raw = invoke(
            [
                "curl", "--disable", "--silent", "--show-error", "--fail", "--max-time", "45",
                "--noproxy", "*", "--unix-socket", self.sock, "http://localhost/api/v1/health",
            ],
            env=self.env,
            cwd=self.root,
        )
        health = json.loads(raw)
        require(
            isinstance(health, dict)
            and health.get("ok") is True
            and health.get("apiVersion") == "coven.daemon.v1"
            and isinstance(health.get("capabilities"), dict),
            "invalid owner-local daemon health",
        )
        projects = health["capabilities"].get("projectsV1", False)
        require(isinstance(projects, bool), "invalid projectsV1 capability")
        if not projects:
            return

        # Only the directory created by this Home may be registered.
        require(
            self.project == self.root / "project"
            and os.path.samestat(self.project_stat, self.project.lstat()),
            "disposable project directory changed",
        )
        try:
            invoke(
                [self.coven, "project", "create", "--name", "Digest", "--root", self.project],
                env=self.env,
                cwd=self.root,
            )
        except RuntimeError as error:
            raise RuntimeError(f"disposable project enrollment failed: {error}") from error

    def provision(self):
        self.enroll_project()
        self.action(
            dict(
                action="coven.familiars.ledger.register.v1",
                adoptionKey="register:sage:canary",
                familiarId="sage",
            )
        )
        # An explicit owner action provisions only public metadata into the consumer config.
        pin = self.action(command("pin"))
        self.public_pin = pin
        write_config(self.cfg, self.data, self.sock, pin, allow_fresh=True)
        tomorrow = ("MO", "TU", "WE", "TH", "FR", "SA", "SU")[
            (datetime.now(timezone.utc).weekday() + 1) % 7
        ]
        definition = dict(
            schemaVersion=1,
            id="digest",
            name="Digest canary",
            status="ACTIVE",
            rrule="FREQ=WEEKLY;BYDAY=" + tomorrow + ";BYHOUR=4",
            timezone="utc",
            misfire="latest",
            overlap="forbid",
            timeoutMinutes=5,
            runtime="psyche",
            familiarId="sage",
            cwd=str(self.project),
            prompt="Hash the bounded public input.",
            authority=dict(
                actionType="analysis.read",
                riskClass="R0",
                capabilities=["analysis.read"],
                scopes=[
                    dict(
                        kind="filesystem",
                        root="project",
                        path="psyche-input.txt",
                        access="read",
                        recursive=False,
                    )
                ],
                proposalSafe=False,
                psycheRequest=dict(operation="sha256", text=TEXT),
            ),
        )
        self.action(
            dict(
                action="coven.automations.definition.create.v1",
                definition=definition,
                adoptionKey="create:digest:canary",
            )
        )
        return definition

    def unread(self, payload):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(45)
            s.connect(str(self.sock))
            wire = json.dumps(payload).encode()
            s.sendall(
                b"POST /api/v1/actions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nConnection: close\r\n"
                + f"Content-Length: {len(wire)}\r\n\r\n".encode()
                + wire
            )
            # Leave the entire response in the kernel. No acknowledgement bytes are consumed.
            deadline = time.monotonic() + 45
            size = 1
            while size <= 1024 and time.monotonic() < deadline:
                buf = s.recv(size, socket.MSG_PEEK)
                require(buf, "daemon disconnected before responding")
                if buf.endswith(b"\r\n"):
                    require(
                        buf.split(b" ", 2)[:2] in ([b"HTTP/1.1", b"200"], [b"HTTP/1.0", b"200"]),
                        "dropped response was a refusal",
                    )
                    return
                if len(buf) == size:
                    size += 1
                else:
                    time.sleep(0.01)
            raise RuntimeError("incomplete response status")


@contextmanager
def withhold_host_observations(h):
    # The installed host CLI has exited. Move its closed files together in this
    # disposable home to simulate unavailable evidence, preserving the original
    # database outside the consumer's lookup path.
    backup = h.root / "withheld-host"
    backup.mkdir(mode=0o700)
    name = "automation-host.sqlite3"
    originals = [h.data / (name + suffix) for suffix in ("", "-wal", "-shm", "-journal")]
    require(originals[0].is_file(), "missing retained host observation")
    saved = []
    try:
        for source in originals:
            if source.exists():
                saved.append((source, source.rename(backup / source.name)))
        with closing(sqlite3.connect((backup / name).as_uri() + "?mode=ro", uri=True)) as db:

            def count():
                return db.execute("SELECT count(*) FROM entries").fetchone()[0]

            require(count() == 1, "expected exactly one invocation in the isolated original host")
            yield
            require(count() == 1, "original host evidence changed during unavailable recovery")
    finally:
        for dest, source in saved:
            require(not dest.exists(), "recovery created a replacement host store")
            if source.exists():
                source.rename(dest)


def scenario(root, coven, psyche, name, retain=None):
    h = Home(root, coven, psyche)
    h.setup()
    with h.running() as pid:
        h.provision()
        initial = h.count()
        require(initial == 0, "nonempty host baseline")
        h.unread(h.dispatch)
        adopted = h.action(h.lookup)
        require(adopted["receipt"] is None, "receipt existed before settlement")
        packet = adopted["packet"]
        packetfile = root / "packet.json"
        write_private(packetfile, json.dumps(packet))
        first = h.operator("lookup", "--packet", packetfile)
        require(first.get("result") and h.count() == 1, "host did not execute once before restart")
        require(
            first["result"]["outputDigest"] == "sha256:" + hashlib.sha256(TEXT.encode()).hexdigest(),
            "host output digest differs from the independent witness",
        )
        if name == "interrupted-recovery":
            h.unread(h.lookup)
        require(pid != h.daemon("restart"), "daemon did not restart")
        if name == "interrupted-recovery":
            with withhold_host_observations(h):
                unknown = h.operator("lookup", "--packet", packetfile, expected=4)
                require(
                    unknown.get("status") == "indeterminate"
                    and unknown.get("executionId") == first["result"]["executionId"],
                    "missing host result settled an execution",
                )
                failed = h.action(h.dispatch, 422)
                require(failed == "ILLEGAL_TRANSITION", "producer did not refuse unavailable recovery")
                require(
                    h.action(h.lookup)["receipt"] is None,
                    "receipt committed while the host was unavailable",
                )
        recovered = h.action(h.dispatch)
        require(
            recovered["packet"] == packet and recovered["result"] == first["result"],
            "recovery identity or result changed",
        )
        report = dict(
            control=name,
            execution=first["result"]["executionId"],
            attempt=packet["invocation"]["attemptId"],
            receipt=None,
            workerDispatchCounts=[initial, 1, h.count()],
        )
        print(json.dumps(dict(observation="recovered-before-settlement", **report)), flush=True)
        if name == "changed-correlation":
            report["refusal"] = h.action(dict(h.dispatch, expectedRevision=2), 409)
            require(report["refusal"] == "ADOPTION_REPLAY_MISMATCH", "unexpected conflict refusal")
            h.action(dict(action="coven.automations.definition.pause.v1", id="digest",
                          expectedRevision=1, adoptionKey="pause:exported-packet"))
            # A new host with the real, independently provisioned public pin still needs a
            # live authorization. A retained packet from before withdrawal cannot create state.
            fresh_data = root / "unseen-host"
            fresh_data.mkdir(mode=0o700)
            fresh_config = root / "unseen.toml"
            write_config(fresh_config, fresh_data, h.sock, h.public_pin, allow_fresh=True)
            before = h.operator("host-count", config=fresh_config)["count"]
            denied = h.operator("adopt", "--packet", packetfile, config=fresh_config, expected=5)
            after = h.operator("host-count", config=fresh_config)["count"]
            require(denied["status"] == "live_authorization_required", "exported packet authorized fresh work")
            require(before == after == 0 and not any(fresh_data.iterdir()), "unseen host acquired state")
            report["exportedPacketAfterPause"] = denied["status"]
            report["unseenHostCounts"] = [before, after]
        elif name == "interrupted-recovery":
            report["withheldResultStatus"] = unknown["status"]
            report["withheldRecoveryCode"] = failed
            state = h.action(h.lookup)
            require(
                state["packet"] == packet and state["receipt"] is None,
                "interrupted recovery acquired a terminal receipt",
            )
        else:
            receipt = h.action(command("settle", adoptionKey=KEY, result=recovered["result"]))
            require(h.action(h.lookup)["receipt"] == receipt, "producer did not retain the same receipt")
            path = root / "receipt.json"
            write_private(path, json.dumps(receipt))
            h.daemon("stop")
            require(not h.sock.exists(), "producer socket still available during offline verification")
            verified = h.operator("verify", "--receipt", path)
            require(
                verified["status"] == "verified" and verified["result"] == recovered["result"],
                "offline verification failed",
            )
            require(
                verified["receiptId"] == receipt["baseReceipt"]["receiptId"], "verified another receipt"
            )
            report["receipt"] = verified["receiptId"]
            report["baseReceiptDigest"] = receipt["baseReceipt"]["integrity"]["value"]
            report["signedEvidenceDigest"] = receipt["receiptEvidence"]["authentication"]["signedDigest"]
            report["producerPublicKeySha256"] = hashlib.sha256(
                bytes.fromhex(h.public_pin["publicKeyDerHex"])
            ).hexdigest()
            if retain is not None:
                report["retainedReceiptSha256"] = save_receipt(h, retain, receipt)
        require(h.count() == 1 and report["workerDispatchCounts"] == [0, 1, 1], "unexpected host count")
        return report


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--coven", type=Path, required=True)
    parser.add_argument("--psyche", type=Path, required=True)
    parser.add_argument(
        "--evidence-dir",
        type=Path,
        help="Create a new private directory and verify the preserved receipt on closed-store backups",
    )
    args = parser.parse_args()
    if args.evidence_dir is not None:
        args.evidence_dir = args.evidence_dir.resolve()
        args.evidence_dir.mkdir(mode=0o700)
    coven, psyche = args.coven.resolve(strict=True), args.psyche.resolve(strict=True)
    print(
        json.dumps(
            {
                name: {"sha256": digest(path), "version": invoke([path, "--version"]).decode().strip()}
                for name, path in (("coven", coven), ("psyche", psyche))
            }
        ),
        flush=True,
    )
    failures = []
    for name in ("lost-ack", "changed-correlation", "interrupted-recovery"):
        with tempfile.TemporaryDirectory(prefix="p18-", dir="/tmp") as temp:
            try:
                print(
                    json.dumps(scenario(Path(temp).resolve(), coven, psyche, name, args.evidence_dir)),
                    flush=True,
                )
            except (RuntimeError, KeyError, subprocess.SubprocessError, OSError) as error:
                print(json.dumps({"control": name, "error": str(error)}), flush=True)
                failures.append(name)
    if failures:
        raise SystemExit("Failed controls: " + ", ".join(failures))


if __name__ == "__main__":
    main()
