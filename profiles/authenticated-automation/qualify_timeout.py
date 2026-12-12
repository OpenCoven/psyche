"""Time out a worker after possible work, and lose an effect's reply (#99 rows 17 and 18).

  timeout    the verifier enters and outlives the runtime's worker deadline. The signed grant
             and the run deadline then pass. Nothing settles and no worker is assigned again.
  ambiguous  the verifier commits its result and Psyche is killed before the producer reads it.
             Every retry is refused while the effect is unresolved. Only the original outcome
             settles, on the original attempt.

The installed binaries run unmodified. The timeout case enrolls the diagnostic fault worker
as the verifier and directs it to hang through the signed request text. The ambiguous case
holds the terminal write as qualify_interrupt.py does. Nothing here grants authority, and
both cases keep the original R0 read grant.
"""

import argparse
from contextlib import closing
from datetime import datetime, timezone
import copy
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import threading
import time

import qualify_installed as fixture
import qualify_interrupt as interrupt
import qualify_pair as pair

HANG_TEXT = fixture.TEXT + " fault:hang"
RETRY = "coven.automations.attempt.retry.v1"


def producer(home):
    """The producer's own run and attempt rows for the pair, read-only."""
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as db:
        runs = [list(row) for row in db.execute(
            "SELECT id, status, timeout_at FROM automation_runs WHERE automation_id = 'pair' ORDER BY id")]
        attempts = [list(row) for row in db.execute(
            "SELECT id, run_id, attempt_number, state, retry_classification FROM automation_attempts"
            " WHERE run_id IN (SELECT id FROM automation_runs WHERE automation_id = 'pair') ORDER BY id")]
    return runs, attempts


def survivors(home):
    """Processes still running from this disposable home's installed workers."""
    listing = subprocess.run(["/bin/ps", "-axo", "pid=,command="], capture_output=True, text=True,
                             check=True).stdout
    root = str(home.root)
    return [line.strip() for line in listing.splitlines()
            if root in line and ("/verifier" in line or "/digest" in line)]


def prepare(home, workers, text):
    definition = copy.deepcopy(home.provision())
    # The signed request text and the granted project bytes must agree.
    fixture.write_private(home.project / "psyche-input.txt", text)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = {
        "profile": pair.PROFILE, "operation": "sha256-then-verify", "text": text,
    }
    home.action({"action": "coven.automations.definition.create.v1",
                 "adoptionKey": "create:pair:v1", "definition": definition})
    pair.write_config(home, home.cfg, home.data, workers, True)
    advertised = home.operator("pair-host-count")
    fixture.require(advertised["counts"] == [0, 0], "worker ledger already has entries")
    return advertised


def held(home, packet_path, execution, snapshot, stage, dispatch, reconcile, config=None):
    """The original execution stays indeterminate. No entry, attempt, result or receipt appears."""
    seen = home.operator("lookup", "--packet", packet_path, expected=interrupt.INDETERMINATE_EXIT, config=config)
    fixture.require(seen == {"status": "indeterminate", "executionId": execution},
                    f"{stage} lookup did not hold the original execution indeterminate")
    fixture.require(home.operator("pair-host-count", config=config)["counts"] == [1, 1],
                    f"{stage} entered a worker")
    interrupt.check_unchanged(home, snapshot, stage, data=None if config is None else snapshot[3])
    if config is not None:
        return {"lookup": seen["status"]}
    status, body = home.action_response(dispatch)
    fixture.require(status != 200, f"{stage} dispatch replay reported a result")
    reconciled = home.action(reconcile)
    fixture.require(reconciled.get("result") is None and reconciled.get("receipt") is None
                    and reconciled.get("receiptId") is None,
                    f"{stage} reconcile invented a result or receipt")
    fixture.require(pair.count_attempts(home) == 1, f"{stage} created an attempt")
    return {"lookup": seen["status"], "replay": interrupt.refusal({"status": status, "body": body}),
            "disposition": reconciled.get("disposition"), "admission": reconciled.get("admission")}


def timeout(home, workers):
    advertised = prepare(home, workers, HANG_TEXT)
    pair.report("advertised", case="timeout", entries=advertised["counts"],
                workerAdmission=advertised.get("workerAdmission"))
    dispatch = pair.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    reconcile = pair.command("reconcile", adoptionKey=pair.KEY)
    started = time.monotonic()
    status, body = home.action_response(dispatch)
    seconds = round(time.monotonic() - started, 3)
    reply = interrupt.refusal({"status": status, "body": body})
    fixture.require(status != 200, "a timed-out verifier reported a result")
    rows, attempts = interrupt.ledger(home.data)
    fixture.require(set(rows) == {"claims.digest", "claims.verifier", "entries.digest", "entries.verifier",
                                  "results.digest"} and len(attempts) == 1,
                    f"unexpected retained ledger rows {sorted(rows)}")
    execution = {row["execution"] for row in rows.values()}
    fixture.require(len(execution) == 1, "the lanes name more than one execution")
    execution = execution.pop()
    left = survivors(home)
    fixture.require(not left, f"a worker survived the runtime deadline: {left}")
    packet = home.action(pair.command("lookup", adoptionKey=pair.KEY))["packet"]
    fixture.require(packet["invocation"]["attemptId"] == attempts[0], "the ledger names another attempt")
    packet_path = home.root / "packet.json"
    fixture.write_private(packet_path, json.dumps(packet))
    snapshot = (rows, attempts, interrupt.reservation(home.data))
    runs, coven_attempts = producer(home)
    pair.report("worker-deadline-passed", case="timeout", entries=[1, 1], attempts=1, attempt=attempts[0],
                execution=execution, dispatch=reply, seconds=seconds, survivors=0, rows=rows,
                run=runs, producerAttempts=coven_attempts)

    seen = held(home, packet_path, execution, snapshot, "reopened", dispatch, reconcile)
    pair.report("reopened-indeterminate", case="timeout", entries=[1, 1], attempts=1, freshAdmission=True, **seen)

    # Let the signed grant and the run deadline pass after the possible work.
    grant = packet["executionBinding"]["authorization"]["validUntil"]
    deadlines = [datetime.fromisoformat(grant.replace("Z", "+00:00"))]
    for _, _, timeout_at in runs:
        if timeout_at:
            deadlines.append(datetime.fromisoformat(timeout_at.replace("Z", "+00:00")))
    wait = max(deadlines) - datetime.now(timezone.utc)
    time.sleep(max(0.0, wait.total_seconds()) + 5)
    fixture.require(not survivors(home), "a worker appeared after the deadline")
    seen = held(home, packet_path, execution, snapshot, "after-deadline", dispatch, reconcile)
    runs_after, coven_after = producer(home)
    fixture.require(len(coven_after) == len(coven_attempts) == 1, "the producer opened another attempt")
    fixture.require(coven_after[0][0] == coven_attempts[0][0], "the producer replaced the original attempt")
    pair.report("deadline-passed-indeterminate", case="timeout", entries=[1, 1], attempts=1, grantValidUntil=grant,
                run=runs_after, producerAttempts=coven_after, **seen)

    pair.write_config(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    seen = held(home, packet_path, execution, snapshot, "restarted", dispatch, reconcile)
    pair.report("restarted-indeterminate", case="timeout", entries=[1, 1], attempts=1, freshAdmission=False,
                run=producer(home)[0], producerAttempts=producer(home)[1], **seen)
    restore(home, workers, packet_path, execution, snapshot, "timeout", advertised)


def restore(home, workers, packet_path, execution, snapshot, case, advertised):
    home.daemon("stop")
    restored = home.root / "restored"
    pair.snap(home, restored)
    config = home.root / "restored.toml"
    pair.write_config(home, config, restored, workers, False)
    seen = held(home, packet_path, execution, snapshot + (restored,), "restore", None, None, config=config)
    pair.report("complete-restore", case=case, execution=execution, entries=[1, 1],
                enrollment=advertised["workerEnrollment"], **seen)


def ambiguous(home, daemon, workers):
    advertised = prepare(home, workers, fixture.TEXT)
    lane = interrupt.Lane(False)
    pair.report("advertised", case="ambiguous", entries=advertised["counts"],
                workerAdmission=advertised.get("workerAdmission"))
    dispatch, reply = interrupt.interrupt(home, daemon, "after", lane)
    reconcile = pair.command("reconcile", adoptionKey=pair.KEY)
    fixture.require(reply.get("status") != 200, "a lost reply reported success")
    rows, attempts = interrupt.ledger(home.data)
    fixture.require(set(rows) == {f"{t}.{r}" for t in interrupt.TABLES for r in ("digest", "verifier")}
                    and len(attempts) == 1, f"unexpected retained ledger rows {sorted(rows)}")
    execution = {row["execution"] for row in rows.values()}.pop()
    snapshot = (rows, attempts, interrupt.reservation(home.data))
    runs, coven_attempts = producer(home)
    fixture.require(len(runs) == 1 and len(coven_attempts) == 1, "expected one run and one attempt")
    run, attempt_number = runs[0][0], coven_attempts[0][2]
    pair.report("effect-committed-reply-lost", case="ambiguous", entries=[1, 1], attempts=1, attempt=attempts[0],
                execution=execution, dispatch=interrupt.refusal(reply), rows=rows, run=runs,
                producerAttempts=coven_attempts)

    def retries(stage):
        """Every retry is refused. No worker enters and the producer's attempts do not move."""
        before = producer(home)[1]
        seen = {}
        for disposition in ("ambiguous", "timed_out", "failed"):
            status, body = home.action_response({
                "action": RETRY, "adoptionKey": f"retry:{stage}:{disposition}", "runId": run,
                "priorAttemptNumber": attempt_number, "priorDisposition": disposition})
            seen[disposition] = interrupt.refusal({"status": status, "body": body})
            fixture.require(status != 200, f"{stage} retry naming {disposition} was accepted")
        fixture.require(seen["ambiguous"] == {"http": 422, "code": "AMBIGUOUS_RETRY_FORBIDDEN"},
                        f"{stage} ambiguous retry answered {seen['ambiguous']}")
        # A Psyche run carries an authority profile, so the generic retry cannot reach it at all.
        for disposition in ("timed_out", "failed"):
            fixture.require(seen[disposition] == {"http": 403, "code": "AUTHORITY_REQUIRED"},
                            f"{stage} retry naming {disposition} answered {seen[disposition]}")
        fixture.require(home.operator("pair-host-count")["counts"] == [1, 1] and producer(home)[1] == before,
                        f"{stage} retry entered a worker or changed the producer attempts")
        fixture.require(interrupt.ledger(home.data) == (rows, attempts), f"{stage} retry changed a ledger row")
        return seen

    pending = home.action(reconcile)
    fixture.require(pending["disposition"] == "result_available" and pending["receipt"] is None,
                    "the committed effect was lost or a receipt appeared")
    result = pending["result"]
    pair.report("unresolved-retry-refused", case="ambiguous", retries=retries("unresolved"),
                disposition=pending["disposition"], receipt=None, entries=[1, 1], attempts=1)

    # A different request is a new attempt. With fresh admission disabled it never enters.
    pair.write_config(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    other = pair.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY + ":other")
    status, body = home.action_response(other)
    fixture.require(interrupt.refusal({"status": status, "body": body}) == {"http": 409, "code": "OVERLAP_FORBIDDEN"},
                    f"a second request answered {interrupt.refusal({'status': status, 'body': body})}")
    fixture.require(producer(home)[1] == coven_attempts, "a second request opened a producer attempt")
    fixture.require(home.operator("pair-host-count")["counts"] == [1, 1], "a second request entered a worker")
    interrupt.check_unchanged(home, snapshot, "second request")
    runs_now, attempts_now = producer(home)
    pair.report("second-request-not-admitted", case="ambiguous", freshAdmission=False,
                reply=interrupt.refusal({"status": status, "body": body}), entries=[1, 1],
                run=runs_now, producerAttempts=attempts_now)
    pair.report("restarted-retry-refused", case="ambiguous", retries=retries("restarted"), freshAdmission=False)

    # The authoritative disposition is the original result, settled once on the original attempt.
    replay = home.action(dispatch)
    fixture.require(replay["result"] == result and replay["packet"]["invocation"]["attemptId"] == attempts[0],
                    "replay returned another outcome or attempt")
    pair.verify_assignments(home, replay["packet"], result)
    receipt = home.action(pair.command("settle", adoptionKey=pair.KEY, result=result))
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result and verified["executionId"] == execution,
                    "the receipt did not verify on the original execution")
    fixture.require(producer(home)[1][0][0] == coven_attempts[0][0], "settlement moved to another attempt")
    pair.report("original-outcome-settled", case="ambiguous", receipt=verified["receiptId"], execution=execution,
                attempt=attempts[0], entries=[1, 1], retries=retries("settled"))
    home.daemon("stop")
    restored = home.root / "restored"
    pair.snap(home, restored)
    config = home.root / "restored.toml"
    pair.write_config(home, config, restored, workers, False)
    kept = home.operator("verify", "--receipt", receipt_path, config=config)
    fixture.require(kept == verified and home.operator("pair-host-count", config=config)["counts"] == [1, 1],
                    "restore lost the settled outcome")
    pair.report("complete-restore", case="ambiguous", status=kept["status"], execution=execution,
                entries=[1, 1], enrollment=advertised["workerEnrollment"])


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--fault-worker", type=lambda path: Path(path).resolve(strict=True),
                     help="the diagnostic worker, enrolled as the verifier for the timeout case")
    cli.add_argument("--case", required=True, choices=("timeout", "ambiguous"))
    args = cli.parse_args()
    if (args.case == "timeout") != bool(args.fault_worker):
        cli.error("the timeout case, and only it, needs --fault-worker")
    pair.report("binary-identities", case=args.case,
                sha256={key: fixture.digest(value) for key, value in vars(args).items() if isinstance(value, Path)})
    workers = {"digest": args.digest, "verifier": args.fault_worker or args.verifier}
    with tempfile.TemporaryDirectory(prefix="psyche-timeout-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, args.coven, args.psyche)
        home.setup()
        with home.running() as daemon:
            if args.case == "timeout":
                timeout(home, workers)
            else:
                ambiguous(home, daemon, workers)


if __name__ == "__main__":
    main()
