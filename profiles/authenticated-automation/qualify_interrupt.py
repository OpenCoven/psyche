"""Interrupt the installed Psyche at the active worker lane's terminal write (scenario 12).

The disposable profile holds Psyche after verifier exit and before the result commit.
An exclusive directory lock holds the following read for the after case. The installed
binaries run unmodified. The checkpoint grants no authority.

  before   kill Psyche while it waits to commit the verifier's terminal result
  after    kill Psyche after that commit and before it reads the result back
  control  hold the same commit, then release it without a kill

With --expectation mismatch the held write is the outcome profile's terminal failure.
"""

import argparse
import copy
from contextlib import closing
import fcntl
import hashlib
import json
import os
from pathlib import Path
import signal
import sqlite3
import subprocess
import tempfile
import threading
import time

import qualify_installed as fixture
import qualify_outcome as outcome
import qualify_pair as pair

LEDGER = "automation-pair-host.sqlite3"
TABLES = ("claims", "entries", "results")
# The operator CLI exits with this status for an indeterminate execution.
INDETERMINATE_EXIT = 4


class Lane:
    """The pair profile under test: the original pair, or the outcome profile's failure."""

    def __init__(self, failing):
        self.expectation = outcome.sha("another input") if failing else None
        self.profile = outcome.PROFILE if failing else pair.PROFILE

    def command(self, op, **fields):
        return {"action": f"coven.automations.psyche.{op}.v1", "profile": self.profile, **fields}

    def request(self):
        request = {"profile": self.profile, "operation": "sha256-then-verify", "text": fixture.TEXT}
        if self.expectation:
            request["expectedDigest"] = self.expectation
        return request

    def configure(self, home, target, data, workers, allow_fresh):
        outcome.write_config(home, target, data, workers, allow_fresh, outcome=bool(self.expectation))

    def advertised(self, home, config=None):
        selector = ("--profile", self.profile) if self.expectation else ()
        return home.operator("pair-host-count", *selector, config=config)

    def verify(self, home, packet, result):
        if self.expectation:
            outcome.verify_outcome(home, packet, result, self.expectation)
            fixture.require(result["outcome"] == "failed", "the recovered aggregate is not the failure")
        else:
            pair.verify_assignments(home, packet, result)


def wait_for(test, reason, seconds=3.0, pause=0.0002):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = test()
        if value:
            return value
        time.sleep(pause)
    raise RuntimeError(reason)


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    state = subprocess.run(["/bin/ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True)
    return state.returncode == 0 and not state.stdout.strip().startswith("Z")


def descendants(root):
    listing = subprocess.run(
        ["/bin/ps", "-axo", "pid=,ppid=,command="], capture_output=True, text=True, check=True
    ).stdout
    table = [line.split(None, 2) for line in listing.splitlines()]
    found, frontier = [], {str(root)}
    while frontier:
        level = [row for row in table if len(row) == 3 and row[1] in frontier]
        frontier = {row[0] for row in level}
        found += [(int(row[0]), row[2]) for row in level]
    return found


class QualificationGate:
    """One private checkpoint selected for this disposable profile."""

    def __init__(self, home, point):
        self.point = point
        self.directory = home.root / "qualification-gate"
        self.directory.mkdir(mode=0o700)
        self.released = False

    def install(self, home, lane):
        extension = getattr(
            lane,
            "extension",
            outcome.EXTENSION if lane.expectation else pair.EXTENSION,
        )
        lines = [f'[extensions."{extension}".qualificationGate]',
                 f'directory = {json.dumps(str(self.directory))}',
                 f'point = {json.dumps(self.point)}']
        fixture.write_private(home.cfg, home.cfg.read_text() + "\n".join(lines) + "\n")

    def marker(self, state):
        return self.directory / f"{self.point}.{state}"

    def wait(self):
        wait_for(self.marker("reached").is_file,
                 f"Psyche never reached {self.point}", seconds=20, pause=0.001)

    def release(self):
        if self.released:
            return
        path = self.marker("release")
        if not path.exists():
            path.touch(mode=0o600)
        self.released = True


class Gate:
    """This process's write lock on the pair ledger. Readers are unaffected."""

    def __init__(self, path):
        self.reader = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True, isolation_level=None)
        self.writer = sqlite3.connect(path, isolation_level=None, timeout=0)
        self.held = False

    def present(self, table, role):
        query = f"SELECT 1 FROM {table} WHERE role = ?"
        try:
            return self.reader.execute(query, (role,)).fetchone() is not None
        except sqlite3.OperationalError:
            return False

    def close(self):
        def take():
            try:
                self.writer.execute("BEGIN IMMEDIATE")
                return True
            except sqlite3.OperationalError:
                return False

        wait_for(take, "could not take the ledger write lock")
        self.held = True

    def open(self):
        if self.held:
            self.writer.execute("ROLLBACK")
            self.held = False

    def shut(self):
        self.open()
        self.reader.close()
        self.writer.close()


def ledger(data):
    """Every retained ledger row as a digest, so reopened state is compared exactly."""
    rows = {}
    with closing(sqlite3.connect((data / LEDGER).as_uri() + "?mode=ro", uri=True)) as db:
        for table in TABLES:
            for row in db.execute(f"SELECT * FROM {table} ORDER BY execution, role"):
                encoded = json.dumps([v.hex() if isinstance(v, bytes) else v for v in row])
                rows[f"{table}.{row[1]}"] = {
                    "execution": row[0],
                    "sha256": hashlib.sha256(encoded.encode()).hexdigest(),
                }
        attempts = [row[0] for row in db.execute("SELECT DISTINCT attempt FROM claims")]
    return rows, attempts


def reservation(data):
    """The parent ledger's retained rows for this execution, as one digest per table."""
    digests = {}
    with closing(sqlite3.connect((data / "automation.sqlite3").as_uri() + "?mode=ro", uri=True)) as db:
        names = [r[0] for r in db.execute(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")]
        for name in names:
            body = [[v.hex() if isinstance(v, bytes) else v for v in row]
                    for row in db.execute(f'SELECT * FROM "{name}" ORDER BY 1')]
            digests[name] = hashlib.sha256(json.dumps(body).encode()).hexdigest()
    return digests


def prepare(home, workers, lane):
    definition = copy.deepcopy(home.provision())
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = lane.request()
    home.action({"action": "coven.automations.definition.create.v1",
                 "adoptionKey": "create:pair:v1", "definition": definition})
    lane.configure(home, home.cfg, home.data, workers, True)
    advertised = lane.advertised(home)
    fixture.require(advertised["counts"] == [0, 0], "worker ledger already has entries")
    return advertised


def check_terminal_boundary(data, psyche, committed):
    expected = {"claims.digest", "entries.digest", "results.digest", "claims.verifier", "entries.verifier"}
    if committed:
        expected.add("results.verifier")
    rows, attempts = ledger(data)
    fixture.require(set(rows) == expected and len(attempts) == 1,
                    f"unexpected rows at the verifier terminal write: {sorted(rows)}")
    fixture.require(not descendants(psyche), "worker still alive at terminal write")


def interrupt(home, daemon, case, lane):
    """Hold the verifier lane at its terminal write and apply the selected interruption."""
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    reply = {}

    def send():
        try:
            reply["status"], reply["body"] = home.action_response(dispatch)
        except RuntimeError as failure:
            reply["error"] = str(failure)

    checkpoint = QualificationGate(home, "before-verifier-result")
    checkpoint.install(home, lane)
    caller = threading.Thread(target=send)
    directory = os.open(home.data, os.O_RDONLY)
    try:
        caller.start()
        checkpoint.wait()
        hosts = [pid for pid, command in descendants(daemon) if " automation adopt " in command]
        fixture.require(len(hosts) == 1, "expected one Psyche adoption process")
        psyche = hosts[0]
        check_terminal_boundary(home.data, psyche, False)
        if case == "after":
            # Hold the read following the commit. Only a retained result can advance us.
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
            checkpoint.release()
            wait_for(lambda: "results.verifier" in ledger(home.data)[0],
                     "the terminal result never committed")
            check_terminal_boundary(home.data, psyche, True)
        fixture.require(alive(psyche), "Psyche exited before the interruption point")
        pair.report("held-at-terminal-write", case=case, profile=lane.profile,
                    terminalResultCommitted=case == "after", workerExited=True, psycheAlive=True)
        if case != "control":
            os.kill(psyche, signal.SIGKILL)
            wait_for(lambda: not alive(psyche), "Psyche survived the kill", pause=0.002)
    finally:
        os.close(directory)
        checkpoint.release()
        if caller.ident is not None:
            caller.join(60)
    fixture.require(not caller.is_alive(), "the producer never answered the dispatch")
    return dispatch, reply


def refusal(reply):
    body = reply.get("body") or {}
    error = body.get("error") or body.get("reason") or {}
    return {"http": reply.get("status"), "code": error.get("code") if isinstance(error, dict) else None}


def check_unchanged(home, before, label, data=None):
    rows, attempts = ledger(data or home.data)
    fixture.require(rows == before[0] and attempts == before[1], f"{label} changed a retained ledger row")
    fixture.require(reservation(data or home.data) == before[2], f"{label} changed the parent ledger")


def qualify(home, daemon, workers, case, lane):
    advertised = prepare(home, workers, lane)
    dispatch, reply = interrupt(home, daemon, case, lane)
    rows, attempts = ledger(home.data)
    executions = {row["execution"] for row in rows.values()}
    expected_rows = {"claims.digest", "claims.verifier", "entries.digest", "entries.verifier", "results.digest"}
    if case != "before":
        expected_rows.add("results.verifier")
    fixture.require(set(rows) == expected_rows and len(executions) == 1 and len(attempts) == 1,
                    f"unexpected retained ledger rows {sorted(rows)}")
    execution = executions.pop()
    counts = lambda config=None: lane.advertised(home, config)["counts"]
    fixture.require(counts() == [1, 1] and pair.count_attempts(home) == 1,
                    "the interruption changed the entry or attempt counts")

    packet = home.action(lane.command("lookup", adoptionKey=pair.KEY))["packet"]
    fixture.require(packet["invocation"]["attemptId"] == attempts[0],
                    "the ledger names another worker attempt")
    packet_path = home.root / "packet.json"
    fixture.write_private(packet_path, json.dumps(packet))
    snapshot = (rows, attempts, reservation(home.data))
    identity = dict(execution=execution, attempt=attempts[0], rows=rows)

    if case == "before":
        fixture.require(reply.get("status") != 200, "an interrupted dispatch reported success")
        pair.report("interrupted-before-commit", producer=refusal(reply), **identity)
        for stage in ("reopened", "restarted"):
            seen = home.operator("lookup", "--packet", packet_path, expected=INDETERMINATE_EXIT)
            fixture.require(seen == {"status": "indeterminate", "executionId": execution},
                            f"{stage} lookup did not hold the original execution indeterminate")
            status, body = home.action_response(dispatch)
            fixture.require(status != 200, f"{stage} dispatch replay reported a result")
            reconciled = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
            fixture.require(reconciled.get("result") is None and reconciled.get("receipt") is None,
                            f"{stage} reconcile invented a result or receipt")
            fixture.require(counts() == [1, 1] and pair.count_attempts(home) == 1,
                            f"{stage} recovery entered a worker or created an attempt")
            check_unchanged(home, snapshot, stage)
            pair.report(f"{stage}-indeterminate", entries=[1, 1], attempts=1, execution=execution,
                        replay=refusal({"status": status, "body": body}),
                        disposition=reconciled.get("disposition"), freshAdmission=stage == "reopened")
            if stage == "reopened":
                lane.configure(home, home.cfg, home.data, workers, False)
                home.daemon("restart")
    else:
        if case == "control":
            fixture.require(reply.get("status") == 200, f"released dispatch failed: {refusal(reply)}")
            result = reply["body"]["result"]["result"]
        else:
            fixture.require(reply.get("status") != 200, "an interrupted dispatch reported success")
            pair.report("interrupted-after-commit", producer=refusal(reply), **identity)
            pending = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
            fixture.require(pending["disposition"] == "result_available" and pending["receipt"] is None,
                            "reopen lost the committed result or reported a receipt")
            result = pending["result"]
        fixture.require(result["executionId"] == execution, "the result names another execution")
        replay = home.action(dispatch)
        fixture.require(replay["result"] == result and replay["packet"] == packet,
                        "dispatch replay returned a different result")
        lane.verify(home, packet, result)
        check_unchanged(home, snapshot, "replay")
        receipt = home.action(lane.command("settle", adoptionKey=pair.KEY, result=result))
        receipt_path = home.root / "receipt.json"
        fixture.write_private(receipt_path, json.dumps(receipt))
        verified = home.operator("verify", "--receipt", receipt_path)
        fixture.require(verified["result"] == result and verified["executionId"] == execution,
                        "the terminal receipt did not verify on the original execution")
        fixture.require(not lane.expectation or receipt["baseReceipt"]["outcome"] == outcome.FAILED_OUTCOME,
                        "the recovered failure settled with another outcome")
        lane.configure(home, home.cfg, home.data, workers, False)
        home.daemon("restart")
        reopened = home.action(lane.command("reconcile", adoptionKey=pair.KEY))
        fixture.require(reopened["result"] == result and reopened["receipt"] == receipt,
                        "restart changed the recovered result or receipt")
        fixture.require(counts() == [1, 1] and pair.count_attempts(home) == 1,
                        "recovery entered a worker or created an attempt")
        rows_now, attempts_now = ledger(home.data)
        fixture.require(rows_now == rows and attempts_now == attempts, "recovery changed a ledger row")
        pair.report("recovered-result-and-aggregate", case=case, entries=[1, 1], attempts=1,
                    receipt=verified["receiptId"], freshAdmission=False, result=result, **identity)

    home.daemon("stop")
    restored = home.root / "restored"
    pair.snap(home, restored)
    config = home.root / "restored.toml"
    lane.configure(home, config, restored, workers, False)
    fixture.require(counts(config) == [1, 1], "restore changed the observed entries")
    rows_restored, attempts_restored = ledger(restored)
    fixture.require(rows_restored == rows and attempts_restored == attempts, "restore changed a ledger row")
    if case == "before":
        seen = home.operator("lookup", "--packet", packet_path, expected=INDETERMINATE_EXIT, config=config)
        fixture.require(seen == {"status": "indeterminate", "executionId": execution},
                        "restore resolved an interrupted lane")
    else:
        seen = home.operator("verify", "--receipt", home.root / "receipt.json", config=config)
        fixture.require(seen["status"] == "verified" and seen["executionId"] == execution,
                        "restore lost the verified result")
    pair.report("complete-restore", case=case, status=seen["status"], execution=execution,
                entries=[1, 1], enrollment=advertised["workerEnrollment"])


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--case", required=True, choices=("before", "after", "control"))
    cli.add_argument("--expectation", choices=("none", "mismatch"), default="none",
                     help="hold the original pair's success, or the outcome profile's terminal failure")
    args = cli.parse_args()
    lane = Lane(args.expectation == "mismatch")
    pair.report("binary-identities", case=args.case,
                sha256={key: fixture.digest(value) for key, value in vars(args).items() if isinstance(value, Path)})
    with tempfile.TemporaryDirectory(prefix="psyche-interrupt-", dir="/tmp") as root:
        home = fixture.Home(Path(root).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running() as daemon:
            qualify(home, daemon, {"digest": args.digest, "verifier": args.verifier}, args.case, lane)


if __name__ == "__main__":
    main()
