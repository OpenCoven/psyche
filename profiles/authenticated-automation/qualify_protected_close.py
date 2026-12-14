"""Qualify recovery of an abandoned protected request through installed owner and worker processes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from datetime import datetime, timezone
import copy
import ctypes
import json
import os
from pathlib import Path
import shutil
import sqlite3
import sys
import subprocess
import tempfile
import time

import qualify_protected as protected

fixture = protected.fixture
pair = protected.pair
PROFILE = "coven.psyche.protected-step.v2"
EXTENSION = "psyche.automation.protected-close.v1"
KEY = "protect:close:one"
ADJUNCT = "automation-protected-step.sqlite3"


def command(verb, **fields):
    return protected.owner_command(verb, profile=PROFILE, adoptionKey=KEY, **fields)


def configure(home, workers, fresh):
    protected.configure(home, workers, fresh, True)
    fixture.write_private(home.cfg, home.cfg.read_text() + f'\n[extensions."{EXTENSION}"]\nenabled = true\n')


def worker_rows(home):
    with closing(protected.read_db(home.data / "automation-pair-host.sqlite3")) as db:
        return db.execute(
            "SELECT c.execution, c.role, c.attempt, e.observation, r.result FROM claims c "
            "JOIN entries e USING(execution,role) JOIN results r USING(execution,role) ORDER BY c.role"
        ).fetchall()


def assert_no_effect(home, pending_counts, original_rows):
    counts = protected.evidence_counts(home)
    assert counts["workers"] == [1, 1] and worker_rows(home) == original_rows
    for name in ("attempts", "bindings", "requests", "decisions", "threadsConsumptions"):
        assert counts[name] == pending_counts[name], name
    assert counts["markers"] == counts["consumptions"] == 0
    with closing(protected.read_db(home.home / "coven.sqlite3")) as issuer:
        assert issuer.execute(
            "SELECT count(*) FROM automation_psyche_protected_approvals_v1 WHERE adoption_key=?", (KEY,)
        ).fetchone() == (0,)
    return counts


def seed(home, workers, baseline=None):
    if baseline is None:
        baseline = home.provision()
    configure(home, workers, True)
    graph, result = protected.original_graph(home, baseline)
    original_rows = worker_rows(home)
    assert len(original_rows) == 2 and all(row[0] == graph["graphId"] and row[2] == graph["attemptId"] for row in original_rows)
    protected.register(home, baseline, "marker", False, pair.KEY, profile=PROFILE)
    response = home.action(command("prepare", expectedRevision=1, automationId="marker"))
    pending = response["packet"]
    assert response["host"]["status"] == "pending" and all(pending[k] == v for k, v in graph.items())
    counts = protected.evidence_counts(home)
    assert counts["workers"] == [1, 1] and counts["requests"] == 1 and counts["markers"] == counts["consumptions"] == 0
    return pending, result, original_rows, counts


def scope(pending):
    return {k:pending[k] for k in ("approvalRef", "scopeDigest", "attemptId")}


def until_expired(pending):
    stop = datetime.fromisoformat(pending["expiresAt"].replace("Z", "+00:00"))
    delay = (stop - datetime.now(timezone.utc)).total_seconds()
    assert 0 < delay <= 301
    protected.report("waiting-for-original-signed-deadline", attempt=pending["attemptId"], expiresAt=pending["expiresAt"])
    time.sleep(delay + 0.1)


def backup_db(source, destination):
    with closing(protected.read_db(source)) as reader, closing(sqlite3.connect(destination)) as copied:
        reader.backup(copied)
    destination.chmod(0o600)


def check_closure(home, response, pending, outcome):
    closed = response["packet"]
    host = response["host"]
    assert response["status"] == host["status"] == "closed" and closed["outcome"] == host["outcome"] == outcome
    assert closed["profile"] == "coven.psyche.protected-close.v1"
    assert closed["pendingDigest"] == pair.digest_json(pending)
    closed_at = datetime.fromisoformat(closed["closedAt"].replace("Z", "+00:00"))
    deadline = datetime.fromisoformat(pending["expiresAt"].replace("Z", "+00:00"))
    assert outcome != "expired" or closed_at >= deadline
    for field in ("producerInstance", "invocationId", "attemptId", "graphId", "laneId", "stepId",
                  "approvalRef", "scopeDigest", "requestDigest"):
        assert closed[field] == pending[field], field
    closure_digest = pair.digest_json(closed)
    assert host["closureDigest"] == closure_digest and host["closedAt"] == closed["closedAt"]
    replay = protected.operator(home, "protected-close", closed)
    assert replay == host
    assert protected.operator(home, "protected-lookup", pending) == host
    with closing(protected.read_db(home.data / "automation.sqlite3")) as parent:
        assert parent.execute("SELECT kind,digest FROM protected_outcomes WHERE execution=?", (pending["graphId"],)).fetchall() == [("close", closure_digest)]
    with closing(protected.read_db(home.data / ADJUNCT)) as adjunct:
        rows = adjunct.execute("SELECT public_details_json FROM audit_events WHERE event_code='protected_step_closed' AND correlation_id=?", (pending["graphId"],)).fetchall()
        assert len(rows) == 1 and json.loads(rows[0][0]) == closed
        graph, = protected.read_records(adjunct, "graph")
        node, = protected.read_records(adjunct, "graph_node")
        assert node["graph_id"] == graph["graph_id"]
        for record, state in ((graph["graph_id"], "failed"), (node["node_id"], "skipped")):
            terminal = adjunct.execute("SELECT to_state FROM transitions WHERE record_id=? ORDER BY sequence DESC LIMIT 1", (record,)).fetchone()
            assert terminal == (state,), (record,terminal,state)
    return closure_digest


def reopened(home, result, receipt):
    found = home.action(pair.command("reconcile", adoptionKey=pair.KEY))
    assert found["receipt"] == receipt and found["result"] == result
    path = home.root / "close-receipt.json"
    fixture.write_private(path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", path)
    assert verified["status"] == "verified" and verified["result"] == result
    assert verified["receiptId"] == receipt["baseReceipt"]["receiptId"]


def check_snapshots(home, workers, pending_copy, receipt, result):
    path = home.root / "close-receipt.json"
    fixture.write_private(path, json.dumps(receipt))
    for label in ("complete", "absent", "pending"):
        restored = home.root / ("consumer-" + label)
        restored.mkdir(mode=0o700)
        for db in home.data.glob("*.sqlite3"):
            if db.name == ADJUNCT and label == "absent":
                continue
            backup_db(pending_copy if db.name == ADJUNCT and label == "pending" else db, restored / db.name)
        cfg = home.root / (label + ".toml")
        pair.write_config(home, cfg, restored, workers, False)
        fixture.write_private(cfg, cfg.read_text() + f'\n[extensions."{protected.EXTENSION}"]\nenabled = true\n[extensions."{EXTENSION}"]\nenabled = true\n')
        verified = home.operator("verify", "--receipt", path, config=cfg, expected=0 if label == "complete" else 5)
        if label == "complete":
            assert verified["status"] == "verified" and verified["result"] == result
        else:
            assert verified == {"status": "storage_unavailable"}
        assert home.operator("pair-host-count", config=cfg)["counts"] == [1, 1]
        protected.report("closed-consumer-restore", snapshot=label, status=verified["status"], workerEntries=[1, 1])


RECOVERY_RECORD = "copied-home-recovery.json"


class CopiedStoresNotRestored(RuntimeError):
    """Raised when copied-store cleanup fails. ``held`` names any directory still holding originals."""

    def __init__(self, message, failures, held=None):
        super().__init__(message)
        self.failures, self.held = failures, held


def record_holding(held, entries, status, failures=()):
    # Replace the record only once the new one is complete, so a failed write
    # leaves the last usable record in place.
    pending = held / (RECOVERY_RECORD + ".pending")
    fixture.write_private(pending, json.dumps({
        "status": status, "pid": os.getpid(),
        "originals": {name: str(path) for name, path in entries},
        "failures": [f"{name}: {type(error).__name__}: {error}" for name, error in failures],
    }, indent=2, sort_keys=True) + "\n")
    os.replace(pending, held / RECOVERY_RECORD)


def rename_noreplace(source, destination):
    """Rename atomically, raising instead of replacing anything at ``destination``.

    A plain POSIX rename silently replaces an empty directory that a lingering
    writer recreated after the last check. Where no atomic form exists, fail so
    the caller keeps the original held.
    """
    if os.name == "nt":
        os.rename(source, destination)  # Windows never replaces an existing destination.
        return
    libc = ctypes.CDLL(None, use_errno=True)
    paths = (os.fsencode(source), os.fsencode(destination))
    if sys.platform == "darwin" and hasattr(libc, "renamex_np"):
        call = libc.renamex_np
        call.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint)
        result = call(*paths, 0x4)  # RENAME_EXCL
    elif sys.platform.startswith("linux") and hasattr(libc, "renameat2"):
        call = libc.renameat2
        call.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
        result = call(-100, paths[0], -100, paths[1], 1)  # AT_FDCWD, RENAME_NOREPLACE
    else:
        raise OSError(f"no atomic no-replace rename on {sys.platform}")
    if result != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code), str(source), None, str(destination))


def put_back(moved, discard):
    """Restore each original before deleting any working copy. Return failures and names still held."""
    failures, still_held = [], []
    for directory, original, identity in reversed(moved):
        try:
            if not os.path.samestat(original.lstat(), identity):
                raise RuntimeError("held original was replaced")
            # Renaming moves a link or a busy tree as it is, so a lingering writer
            # or an unexpected replacement cannot cost the original its path.
            if os.path.lexists(directory):
                directory.rename(discard / directory.name)
            if os.path.lexists(directory):
                raise RuntimeError("working copy reappeared")
            rename_noreplace(original, directory)
        except Exception as error:
            failures.append((directory.name, error))
            still_held.append(directory.name)
    try:
        shutil.rmtree(discard)
    except Exception as error:
        # Only disposable copies remain. The caller's scratch cleanup removes them.
        failures.append(("working copies", error))
    return failures, still_held


@contextmanager
def copied_home(home, backup=None):
    # Copy stopped state at its original paths. Replacing the enrolled checkout
    # would test ProjectMismatch before we reach the store continuity check.
    # The caller's scratch directory is home.root.parent and is deleted at exit,
    # so originals wait beside it, never inside it.
    assert not home.sock.exists()
    scratch = home.root.parent
    stores = (home.home, home.user, home.data)
    discard = Path(tempfile.mkdtemp(prefix="copied-home-discard-", dir=scratch))
    held = Path(tempfile.mkdtemp(prefix="psyche-copied-home-", dir=scratch.parent))
    entries = [(directory.name, directory) for directory in stores]
    moved, failure = [], None
    try:
        record_holding(held, entries, "holding")
        for directory in stores:
            original = held / directory.name
            # A rename keeps the identity, so take it first: once moved, the store is always tracked.
            identity = directory.lstat()
            directory.rename(original)
            moved.append((directory, original, identity))
            shutil.copytree(backup / directory.name if backup else original, directory)
        yield
    except BaseException as error:
        failure = error
    failures, still_held = put_back(moved, discard)
    keep = bool(still_held)
    if keep:
        try:
            record_holding(held, [e for e in entries if e[0] in still_held], "retained", failures)
        except Exception as error:
            failures.append(("recovery record", error))
    else:
        try:
            unexpected = sorted(set(os.listdir(held)) - {RECOVERY_RECORD})
            if unexpected:
                raise RuntimeError(f"unexpected entries {unexpected}")
            (held / RECOVERY_RECORD).unlink(missing_ok=True)
            held.rmdir()
        except Exception as error:
            failures.append(("holding directory", error))
            keep = True
            try:
                record_holding(held, [], "retained", failures)
            except Exception as record_error:
                failures.append(("recovery record", record_error))
    if failures:
        summary = "; ".join(f"{name}: {type(error).__name__}: {error}" for name, error in failures)
        where = f" Kept {held} for the operator, see {RECOVERY_RECORD} there." if keep else ""
        raise CopiedStoresNotRestored(f"copied-store cleanup failed: {summary}.{where}", failures,
                                      held if keep else None) from (failure or failures[0][1])
    if failure is not None:
        raise failure


def check_case(home, workers, mode, baseline=None):
    verb = "withdraw" if mode == "withdrawal" else "expire"
    outcome = "withdrawn" if mode == "withdrawal" else "expired"
    with home.running():
        pending, result, original_rows, held = seed(home, workers, baseline)
        request = command(verb, **scope(pending))
        pending_copy = home.root / "original-pending.sqlite3"
        backup_db(home.data / ADJUNCT, pending_copy)
        early, _ = home.action_response(command("expire", **scope(pending)))
        assert early != 200
        assert_no_effect(home, held, original_rows)
        if verb == "expire":
            until_expired(pending)
        if mode == "expiry-race":
            # Fresh admission remains enabled during the genuine race. Expiry itself must
            # exclude the late consent. Repeat receipt recovery with fresh admission disabled.
            with ThreadPoolExecutor(max_workers=2) as pool:
                consent, expiry = list(pool.map(home.action_response, [command("approve", **scope(pending)), request]))
            assert consent[0] != 200 and expiry[0] == 200, (consent,expiry)
            protected.report("approval-at-signed-deadline",approvalHttp=consent[0], expiryHttp=expiry[0],
                             deadline=pending["expiresAt"], counts=assert_no_effect(home, held, original_rows))
        configure(home, workers, False)
        home.daemon("restart")
        if mode == "withdrawal":
            home.unread(request)
            home.daemon("restart")
        closed = home.action(request)
        digest = check_closure(home, closed, pending, outcome)
        assert home.action(command("lookup"))["packet"] == closed["packet"]
        assert home.action(command("reconcile"))["host"] == closed["host"]
        conflict = command("withdraw" if verb == "expire" else "expire", **scope(pending))
        status, _ = home.action_response(conflict)
        assert status != 200
        assert_no_effect(home, held, original_rows)
        receipt = home.action(pair.command("settle", adoptionKey=pair.KEY, result=result))
        extension = receipt["protectedClosure"]
        original_receipt = {key:value for key,value in receipt.items() if key != "protectedClosure"}
        assert extension["closureDigest"] == digest and extension["receiptDigest"] == pair.digest_json(original_receipt)
        assert extension["receiptId"] == receipt["baseReceipt"]["receiptId"]
        reopened(home, result, receipt)
        with closing(protected.read_db(home.data / "automation.sqlite3")) as ledger:
            phases = ledger.execute("SELECT phase,digest FROM protected_commitments WHERE execution=? ORDER BY phase", (pending["graphId"],)).fetchall()
            assert phases == [(1, pair.digest_json(pending)), (3, pair.digest_json(receipt))]
        assert home.action(request)["packet"] == closed["packet"]
        home.daemon("restart")
        reopened(home, result, receipt)
        final_counts = assert_no_effect(home, held, original_rows)
        check_snapshots(home, workers, pending_copy, receipt, result)
    with copied_home(home), home.running():
        assert home.action(request)["packet"] == closed["packet"]
        reopened(home, result, receipt)
        assert_no_effect(home, held, original_rows)
    protected.report("closed-original-pair", outcome=outcome, attempt=pending["attemptId"],
                     graph=pending["graphId"], lane=pending["laneId"], deadline=pending["expiresAt"],
                     closedAt=closed["packet"]["closedAt"], closureDigest=digest, afterRestore=final_counts,
                     receipt=receipt["baseReceipt"]["receiptId"], freshAdmission=False, lostReply=mode == "withdrawal")


def check_issued_records(home, pending):
    """Read the committed issuer records over a separate, read-only connection."""
    with closing(protected.read_db(home.home / "coven.sqlite3")) as db:
        row = db.execute(
            "SELECT a.packet, a.bundle, d.packet FROM automation_psyche_protected_approvals_v1 a "
            "JOIN automation_psyche_protected_decisions_v2 d USING (adoption_key) "
            "WHERE a.adoption_key = ?", (KEY,),
        ).fetchone()
    assert row is not None
    approval, consent, reservation = map(json.loads, row)
    digest = pair.digest_json(pending)
    state_path = home.home / "protected-continuity-v1" / digest.split(":", 1)[1] / "state"
    journal = json.loads(state_path.read_text())
    assert journal["pendingDigest"] == reservation["pendingDigest"] == digest
    assert journal["decision"] == reservation
    assert journal["issued"] == {"packet": approval, "bundle": consent}
    assert approval["issuedAt"] == reservation["reservedAt"] == consent["approval"]["issued_at"]
    assert approval["issuedAt"] < pending["expiresAt"]
    assert approval["phase"] == "approved" and approval["decisionRef"]
    for field in ("attemptId", "approvalRef", "scopeDigest", "graphId", "laneId", "stepId"):
        assert approval[field] == reservation[field] == pending[field], field
    return approval


def check_serial_approval(home, workers):
    with home.running():
        pending, result, original_rows, _ = seed(home, workers)
        approved = home.action(command("approve", **scope(pending)))
        assert approved["host"]["status"] == "applied"
        assert check_issued_records(home, pending) == approved["packet"]
        assert home.action_response(command("withdraw", **scope(pending)))[0] != 200
        receipt = home.action(pair.command("settle", adoptionKey=pair.KEY, result=result))
        assert "protectedClosure" not in receipt
        configure(home, workers, False)
        home.daemon("restart")
        reopened(home, result, receipt)
        counts = protected.evidence_counts(home)
        assert counts["markers"] == counts["consumptions"] == 1 and worker_rows(home) == original_rows
        protected.report("approved-before-expiry", receipt=receipt["baseReceipt"]["receiptId"], reproducedCounts=counts)


def check_concurrent_consent(home, workers):
    with home.running():
        pending, result, original_rows, held = seed(home, workers)
        commands = [command(verb, **scope(pending)) for verb in ("approve", "withdraw")]
        with ThreadPoolExecutor(max_workers=2) as pool:
            approval, withdrawal = list(pool.map(home.action_response, commands))
        if approval[0] != 200 and withdrawal[0] != 200:
            observed = protected.operator(home, "protected-lookup", pending)
            codes = [(resp[0], resp[1].get("error") or resp[1].get("reason")) for resp in (approval,withdrawal)]
            raise AssertionError((codes, observed["status"], protected.evidence_counts(home)))
        assert (approval[0] == 200) != (withdrawal[0] == 200)
        if withdrawal[0] == 200:
            check_closure(home, withdrawal[1]["result"], pending, "withdrawn")
            assert_no_effect(home, held, original_rows)
            winner = "withdrawal"
        else:
            assert approval[1]["result"]["host"]["status"] == "applied"
            counts = protected.evidence_counts(home)
            assert counts["markers"] == counts["consumptions"] == 1 and worker_rows(home) == original_rows
            winner = "approval"
        receipt = home.action(pair.command("settle", adoptionKey=pair.KEY, result=result))
        configure(home, workers, False)
        home.daemon("restart")
        reopened(home, result, receipt)
        assert ("protectedClosure" in receipt) == (winner == "withdrawal")
        protected.report("concurrent-owner-consent", winner=winner, approvalHttp=approval[0], withdrawalHttp=withdrawal[0],
                         receipt=receipt["baseReceipt"]["receiptId"], counts=protected.evidence_counts(home))


def restore_same_inode(snapshot, live):
    before = live.stat()
    backup_db(snapshot, live)
    after = live.stat()
    assert (before.st_dev, before.st_ino) == (after.st_dev, after.st_ino)


def check_stale_issuer(home, snapshots, pending, original_rows, rewind_worker):
    # The stopped fixture preserves its actual continuity files. Restore authentic
    # older SQLite copies into the original database files at the original paths.
    paths = [home.home / "coven.sqlite3"]
    if rewind_worker:
        paths.extend([home.data / "automation.sqlite3", home.data / ADJUNCT])
    advanced = home.root / "issued-snapshots"
    advanced.mkdir(mode=0o700, exist_ok=True)
    for database in paths:
        backup_db(database, advanced / database.name)
    try:
        for database in paths:
            restore_same_inode(snapshots / database.name, database)
        with home.running():
            first_failure, payload = home.action_response(command("withdraw", **scope(pending)))
            error = payload.get("error", {})
            assert first_failure != 200, "older store produced a new closure after an actual signed issuance"
            assert error.get("code") in ("AMBIGUOUS_RETRY_FORBIDDEN", "ADOPTION_REPLAY_MISMATCH"), error
            assert worker_rows(home) == original_rows
            observed = protected.evidence_counts(home)
            assert observed["markers"] == observed["consumptions"] == 0
            with closing(protected.read_db(home.home / "coven.sqlite3")) as db:
                assert db.execute("SELECT count(*) FROM automation_psyche_protected_decisions_v2").fetchone() == (0,)
            protected.report("stale-original-inode-refused", rewindWorker=rewind_worker,
                             firstFailure=[first_failure,error["code"]], storage="original-inodes",
                             workerEntries=observed["workers"], markers=0, consumptions=0)
    finally:
        for database in paths:
            restore_same_inode(advanced / database.name, database)


def check_unavailable_worker(home, workers):
    # Stop delivery at the process boundary after the real worker has reserved issuance.
    # The owner has already committed the genuine consent when it attempts protected-step.
    flag = home.root / "delivery-disabled"
    relay = home.root / "worker-relay"
    code = (
        "#!" + sys.executable + "\n"
        "import os, sys\n"
        f"if 'protected-step' in sys.argv and os.path.exists({str(flag)!r}):\n"
        "    sys.exit(1)\n"
        f"worker = {str(home.psyche)!r}\n"
        "os.execv(worker, [worker, *sys.argv[1:]])\n"
    )
    fixture.write_private(relay, code)
    relay.chmod(0o700)
    fixture.write_private(home.bridge / "integration.json", json.dumps({
        "executable": str(relay), "executableSha256": fixture.digest(relay),
    }))
    with home.running():
        pending, result, original_rows, held = seed(home, workers)
        snapshots = home.root / "before-issuance"
        snapshots.mkdir(mode=0o700)
        for db in (home.home / "coven.sqlite3", home.data / "automation.sqlite3", home.data / ADJUNCT):
            backup_db(db, snapshots / db.name)
        home.daemon("stop")
        with copied_home(home), home.running():
            copied_status, copied_reply = home.action_response(command("withdraw", **scope(pending)))
            assert copied_status == 422 and copied_reply["error"]["code"] == "AMBIGUOUS_RETRY_FORBIDDEN"
            assert_no_effect(home, held, original_rows)
            protected.report("relocated-pending-store", firstFailure=[copied_status, copied_reply["error"]["code"]],
                             workerEntries=[1, 1], consumptions=0, markers=0)
        home.daemon("start")
        flag.touch(mode=0o600)
        approved, _ = home.action_response(command("approve", **scope(pending)))
        assert approved != 200
        with closing(protected.read_db(home.home / "coven.sqlite3")) as db:
            assert db.execute("SELECT count(*) FROM automation_psyche_protected_approvals_v1 WHERE adoption_key=?", (KEY,)).fetchone() == (1,)
        configure(home, workers, False)
        home.daemon("restart")
        disposition = protected.operator(home, "protected-lookup", pending)
        assert disposition["status"] == "reserved"
        withdrawal, _ = home.action_response(command("withdraw", **scope(pending)))
        assert withdrawal != 200
        settlement, _ = home.action_response(pair.command("settle", adoptionKey=pair.KEY, result=result))
        assert settlement != 200
        pair_result = home.action(pair.command("reconcile", adoptionKey=pair.KEY))
        assert pair_result["receipt"] is None and pair_result["result"] == result
        observed = protected.evidence_counts(home)
        assert observed["consumptions"] == observed["markers"] == 0 and worker_rows(home) == original_rows
        assert observed["requests"] == held["requests"] == 1
        protected.report("issued-approval-with-worker-unavailable", approvalHttp=approved, withdrawalHttp=withdrawal,
                         settlementHttp=settlement, observed=observed, aggregateReceipt=None, issuanceRows=1)


    for rewind_worker in (False, True):
        check_stale_issuer(home, snapshots, pending, original_rows, rewind_worker)
    with home.running():
        assert protected.operator(home, "protected-lookup", pending)["status"] == "reserved"
        assert worker_rows(home) == original_rows


def check_predecessors(home, workers, previous_coven, previous_psyche):
    with home.running():
        baseline = home.provision()
        result = home.action(home.dispatch)["result"]
        receipt = home.action(fixture.command("settle", adoptionKey=fixture.KEY, result=result))
        path = home.root / "prior-digest-receipt.json"
        fixture.write_private(path, json.dumps(receipt))
        initial = home.operator("verify", "--receipt", path)
        assert initial["status"] == "verified" and home.count() == 1
    backup = home.root.with_name("pre-opt-in")
    shutil.copytree(home.root, backup)
    check_case(home, workers, "withdrawal", baseline)
    before = protected.stored_digests(home)
    prior = copy.copy(home)
    prior.coven, prior.psyche = previous_coven, previous_psyche
    with copied_home(home):
        refused = subprocess.run([previous_coven, "daemon", "serve"], env=home.env, cwd=home.root,
                                 capture_output=True, timeout=15, check=False)
        assert refused.returncode != 0 and b"unsupported Psyche bridge schema" in refused.stderr
        cfg = home.root / "previous-consumer.toml"
        fixture.write_config(cfg, home.data, home.sock, home.public_pin, allow_fresh=False)
        old_worker = prior.operator("verify", "--receipt", path, config=cfg, expected=5)
        assert old_worker["status"] == "storage_unavailable"
        assert protected.stored_digests(home) == before
    with copied_home(home, backup):
        fixture.write_config(prior.cfg, prior.data, prior.sock, prior.public_pin, allow_fresh=False)
        fixture.write_private(prior.bridge / "integration.json", json.dumps({
            "executable": str(previous_psyche), "executableSha256": fixture.digest(previous_psyche),
        }))
        with prior.running():
            assert prior.action(prior.lookup)["receipt"] == receipt
            assert prior.operator("verify", "--receipt", path) == initial and prior.count() == 1
    with home.running():
        assert home.action(home.lookup)["receipt"] == receipt
        assert home.operator("verify", "--receipt", path) == initial and home.count() == 1
    protected.report("matched-pre-opt-in-predecessors", receipt=initial["receiptId"], historicalHostEntries=1,
                     previousIssuer=fixture.digest(previous_coven), previousConsumer=fixture.digest(previous_psyche),
                     preservedDatabases=sorted(before))


@contextmanager
def scratch_home(coven, psyche, parent="/tmp"):
    """Yield a fresh disposable home. The scratch directory, but no held original, is deleted at exit."""
    with tempfile.TemporaryDirectory(prefix="p123-", dir=parent) as scratch:
        live = Path(scratch).resolve() / "live"
        live.mkdir(mode=0o700)
        yield fixture.Home(live, coven, psyche)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("coven", "psyche", "digest", "verifier"):
        parser.add_argument("--" + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument("--case", choices=("expiry","expiry-race","withdrawal","approval","race","issued","rollback"), required=True)
    for name in ("previous-coven", "previous-psyche"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    if args.case == "rollback" and (not args.previous_coven or not args.previous_psyche):
        parser.error("rollback requires both previous binaries")
    if not __debug__:
        parser.error("qualification requires enabled Python assertions")
    workers = {"digest": args.digest, "verifier": args.verifier}
    protected.report("binary-identities", sha256={k:fixture.digest(v) for k,v in vars(args).items() if isinstance(v,Path)})
    with scratch_home(args.coven, args.psyche) as home:
        home.setup()
        if args.case == "rollback":
            check_predecessors(home, workers, args.previous_coven, args.previous_psyche)
        elif args.case == "approval":
            check_serial_approval(home, workers)
        elif args.case == "race":
            check_concurrent_consent(home, workers)
        elif args.case == "issued":
            check_unavailable_worker(home, workers)
        else:
            check_case(home, workers, args.case)


if __name__ == "__main__":
    main()
