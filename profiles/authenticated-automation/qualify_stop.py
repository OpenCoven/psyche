"""Stop one exact attempt at three points of a live installed pair execution (#99).

  before   the owner stop commits before the producer issues the host permit
  between  it commits while the digest worker runs, before the verifier is admitted
  race     it commits after both workers were admitted, while the verifier's result is held
  rollback no stop: the previous pair reopens receipts the candidate pair settled

The installed binaries run unmodified. This process holds each point with a signal or an
ordinary SQLite write lock on the pair ledger, as qualify_interrupt.py does, and sends the
stop through the owner socket. Nothing here grants authority.

With --expectation mismatch the pair is the outcome profile and its verifier fails.
"""

import argparse
from contextlib import closing
import copy
import json
import os
from pathlib import Path
import shutil
import signal
import sqlite3
import tempfile
import threading
import time

import qualify_installed as fixture
import qualify_interrupt as interrupt
import qualify_outcome as outcome
import qualify_pair as pair

STOP = "stop:pair:one"
NOT_FOUND_EXIT = 5
ROLES = ("digest", "verifier")


def attempts(home):
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    try:
        with closing(sqlite3.connect(database, uri=True)) as db:
            return [row[0] for row in db.execute("SELECT id FROM automation_attempts")]
    except sqlite3.OperationalError:
        return []


def stop(home, attempt):
    status, body = home.action_response(
        {"action": "coven.automations.attempt.cancel.v1", "attemptId": attempt, "adoptionKey": STOP})
    seen = interrupt.refusal({"status": status, "body": body})
    result = body.get("result")
    seen["status"] = result.get("status") if isinstance(result, dict) else None
    return seen


def pending(seen):
    return seen == {"http": 409, "code": "CANCEL_PENDING", "status": None}


def rows(home, data=None):
    """The retained pair ledger rows, or nothing when no worker was ever claimed."""
    if not ((data or home.data) / interrupt.LEDGER).is_file():
        return {}, []
    return interrupt.ledger(data or home.data)


def entered(found):
    return [int(f"entries.{role}" in found) for role in ROLES]


def child(parent, marker, reason):
    found = interrupt.wait_for(
        lambda: [pid for pid, text in interrupt.descendants(parent) if marker in text],
        reason, seconds=20, pause=0.001)
    fixture.require(len(found) == 1, f"expected one process: {reason}")
    return found[0]


def hold_worker(gate, psyche, role):
    """Stop one worker between its claim and its entry commit, then let the entry commit."""
    interrupt.wait_for(lambda: gate.present("claims", role), f"the {role} lane was never claimed", seconds=20)
    gate.close()
    fixture.require(not gate.present("entries", role), f"missed the window before the {role} entry commit")
    worker = child(psyche, f"/{role} ", f"no {role} worker under Psyche")
    os.kill(worker, signal.SIGSTOP)
    gate.open()
    interrupt.wait_for(lambda: gate.present("entries", role), f"the {role} entry never committed")
    fixture.require(not gate.present("results", role), "a stopped worker produced a result")
    return worker


def run(home, daemon, case, lane):
    """Dispatch, hold the selected point, commit the stop there and release."""
    dispatch = lane.command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=pair.KEY)
    reconcile = lane.command("reconcile", adoptionKey=pair.KEY)
    reply = {}

    def send():
        try:
            reply["status"], reply["body"] = home.action_response(dispatch)
        except RuntimeError as failure:
            reply["error"] = str(failure)

    caller = threading.Thread(target=send)
    caller.start()
    psyche = child(daemon, " automation adopt ", "no Psyche adoption process under the producer")
    path, gate, resume = home.data / interrupt.LEDGER, None, []
    try:
        if case == "before":
            # A stopped process prints no challenge, so the producer has nothing to sign.
            os.kill(psyche, signal.SIGSTOP)
            resume.append(psyche)
            time.sleep(0.5)
            attempt = interrupt.wait_for(lambda: attempts(home), "the attempt was never reserved")[0]
            fixture.require(home.action(reconcile)["admission"] == "prepared",
                            "missed the window before the host challenge")
            fixture.require(not path.exists(), "a worker was claimed before the host permit")
            held = [0, 0]
        else:
            interrupt.wait_for(path.is_file, "the pair ledger was never created", seconds=20, pause=0.001)
            gate = interrupt.Gate(path)
            if case == "between":
                worker = hold_worker(gate, psyche, "digest")
                resume.append(worker)
                held = [1, 0]
            else:
                worker = hold_worker(gate, psyche, "verifier")
                # Hold the terminal write. Both lanes were admitted and entered.
                gate.close()
                os.kill(worker, signal.SIGCONT)
                interrupt.wait_for(lambda: not interrupt.alive(worker), "the verifier worker did not exit",
                                   pause=0.002)
                time.sleep(0.2)
                held = [1, 1]
            attempt = attempts(home)[0]

        started = time.monotonic()
        first = stop(home, attempt)
        seconds = round(time.monotonic() - started, 3)
        fixture.require(pending(first), f"the stop did not commit as pending: {first}")
        # The stop answered while the execution was still held at this point.
        fixture.require(interrupt.alive(psyche), "Psyche exited before the stop committed")
        if gate:
            found = interrupt.ledger(home.data)[0]
            fixture.require(entered(found) == held, f"entries moved while the stop committed: {sorted(found)}")
            if case == "between":
                fixture.require(interrupt.alive(worker) and "results.digest" not in found
                                and "claims.verifier" not in found,
                                "the digest worker was not running when the stop committed")
            else:
                fixture.require("results.verifier" not in found, "the terminal result was not held")
        pair.report("stop-committed", case=case, profile=lane.profile, entries=held, stop=first,
                    seconds=seconds, psycheAlive=True)
        if gate:
            gate.open()
        for pid in resume:
            os.kill(pid, signal.SIGCONT)
        resume.clear()
    finally:
        for pid in resume:
            try:
                os.kill(pid, signal.SIGCONT)
            except ProcessLookupError:
                pass
        if gate:
            gate.shut()
    caller.join(60)
    fixture.require(not caller.is_alive(), "the producer never answered the dispatch")
    return dispatch, reply, attempt, held


def withheld(home, workers, case, lane, dispatch, reply, attempt, held, advertised):
    """The stop won. No later lane enters, now or after restart, and nothing settles."""
    reconcile = lane.command("reconcile", adoptionKey=pair.KEY)
    counts = lambda config=None: lane.advertised(home, config)["counts"]
    fixture.require(interrupt.refusal(reply) == {"http": 409, "code": "CANCEL_PENDING"},
                    f"the stopped dispatch answered {interrupt.refusal(reply)}")
    found, claimed = rows(home)
    expected = {"between": {"claims.digest", "entries.digest", "results.digest"}, "before": set()}[case]
    fixture.require(set(found) == expected and claimed == ([attempt] if expected else []),
                    f"unexpected retained ledger rows {sorted(found)}")
    packet = home.action(lane.command("lookup", adoptionKey=pair.KEY))["packet"]
    fixture.require(packet["invocation"]["attemptId"] == attempt, "the producer names another attempt")
    packet_path = home.root / "packet.json"
    fixture.write_private(packet_path, json.dumps(packet))
    parent = interrupt.reservation(home.data) if (home.data / "automation.sqlite3").is_file() else None
    final = {"http": 200, "code": None, "status": "cancelled"} if case == "before" else None

    def lookup(config=None):
        if case == "before":
            seen = home.operator("lookup", "--packet", packet_path, expected=NOT_FOUND_EXIT, config=config)
            fixture.require(seen == {"status": "not_found"}, "an attempt stopped before admission has a mapping")
            return None
        seen = home.operator("lookup", "--packet", packet_path, expected=interrupt.INDETERMINATE_EXIT,
                             config=config)
        fixture.require(seen["status"] == "indeterminate" and set(seen) == {"status", "executionId"},
                        "a withheld verifier did not leave the execution indeterminate")
        return seen["executionId"]

    execution = None
    for stage in ("reopened", "restarted"):
        execution = lookup()
        again = stop(home, attempt)
        fixture.require(again == final if final else pending(again), f"{stage} stop replay answered {again}")
        status, body = home.action_response(dispatch)
        replay = interrupt.refusal({"status": status, "body": body})
        fixture.require(status != 200, f"{stage} dispatch replay reported a result")
        seen = home.action(reconcile)
        fixture.require(seen.get("result") is None and seen.get("receipt") is None and seen["receiptId"] is None,
                        f"{stage} reconcile invented a result or receipt")
        fixture.require(seen["stop"]["state"] == ("confirmed_no_entry" if final else "requested")
                        and seen["admission"] == ("withheld" if final else "issuance_committed"),
                        f"{stage} reconcile reported {seen['stop']} {seen['admission']}")
        fixture.require(counts() == held and pair.count_attempts(home) == 1,
                        f"{stage} recovery entered a worker or created an attempt")
        fixture.require(rows(home) == (found, claimed), f"{stage} changed a retained ledger row")
        if parent:
            fixture.require(interrupt.reservation(home.data) == parent, f"{stage} changed the parent ledger")
        pair.report(f"{stage}-stopped", case=case, entries=held, attempts=1, attempt=attempt, execution=execution,
                    stop=again, replay=replay, disposition=seen["disposition"], stopState=seen["stop"]["state"],
                    admission=seen["admission"], receipt=None,
                    freshAdmission=stage == "reopened", rows=found)
        if stage == "reopened":
            lane.configure(home, home.cfg, home.data, workers, False)
            home.daemon("restart")

    home.daemon("stop")
    if case == "between":
        restored = home.root / "restored"
        pair.snap(home, restored)
        config = home.root / "restored.toml"
        lane.configure(home, config, restored, workers, False)
        fixture.require(counts(config) == held and rows(home, restored) == (found, claimed),
                        "restore changed the observed entries or a ledger row")
        fixture.require(lookup(config) == execution, "restore resolved a withheld lane")
    pair.report("stop-held-after-restart", case=case, entries=held, execution=execution,
                enrollment=advertised["workerEnrollment"])


def completed(home, workers, lane, dispatch, reply, attempt, advertised):
    """Both lanes were admitted first. The one committed outcome is kept and settles once."""
    reconcile = lane.command("reconcile", adoptionKey=pair.KEY)
    counts = lambda config=None: lane.advertised(home, config)["counts"]
    seen = home.action(reconcile)
    fixture.require(seen["disposition"] == "result_available" and seen["receipt"] is None
                    and seen["stop"]["state"] == "effect_observed",
                    f"the committed outcome was not retained: {seen['disposition']} {seen['stop']}")
    result = seen["result"]
    if reply.get("status") == 200:
        fixture.require(reply["body"]["result"]["result"] == result, "the dispatch returned another outcome")
    found, claimed = rows(home)
    fixture.require(len(found) == 6 and claimed == [attempt] and counts() == [1, 1]
                    and pair.count_attempts(home) == 1, "expected one attempt and one entry for each worker")
    replay = home.action(dispatch)
    packet = replay["packet"]
    fixture.require(replay["result"] == result and packet["invocation"]["attemptId"] == attempt,
                    "dispatch replay returned a different outcome")
    lane.verify(home, packet, result)
    receipt = home.action(lane.command("settle", adoptionKey=pair.KEY, result=result))
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result, "the terminal receipt did not verify")
    fixture.require(not lane.expectation or receipt["baseReceipt"]["outcome"] == outcome.FAILED_OUTCOME,
                    "the failure settled with another outcome")
    late = stop(home, attempt)
    fixture.require(late["http"] != 200 and late["code"] == "ILLEGAL_TRANSITION",
                    f"a stop after the receipt answered {late}")
    lane.configure(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    reopened = home.action(reconcile)
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt
                    and reopened["stop"]["state"] == "effect_observed",
                    "restart changed the outcome, its receipt or the stop evidence")
    fixture.require(counts() == [1, 1] and pair.count_attempts(home) == 1 and rows(home) == (found, claimed),
                    "recovery entered a worker, created an attempt or changed a ledger row")
    pair.report("one-outcome-kept", case="race", entries=[1, 1], attempts=1, attempt=attempt,
                execution=result["executionId"], dispatch=interrupt.refusal(reply), late=late,
                stopState=reopened["stop"]["state"], receipt=verified["receiptId"], freshAdmission=False, result=result, rows=found)
    home.daemon("stop")
    restored = home.root / "restored"
    pair.snap(home, restored)
    config = home.root / "restored.toml"
    lane.configure(home, config, restored, workers, False)
    kept = home.operator("verify", "--receipt", receipt_path, config=config)
    fixture.require(kept == verified and counts(config) == [1, 1], "restore lost the verified outcome")
    pair.report("complete-restore", case="race", status=kept["status"], execution=result["executionId"],
                entries=[1, 1], enrollment=advertised["workerEnrollment"])


def rollback(home, workers, previous_coven, previous_psyche):
    """Receipts settled through worker admission are read by the previous pair, unchanged."""
    with home.running():
        _, retained, verified = outcome.seed_predecessors(home, workers)
        advertised = home.operator("pair-host-count")
    prior = copy.copy(home)
    prior.coven, prior.psyche = previous_coven, previous_psyche
    paths = {name: home.root / f"prior-{name}-receipt.json" for name in retained}
    # Keep the absolute paths the owner attested. Only this runner's stopped temporary home
    # is replaced by a copy, and the original is put back afterwards.
    live = home.root.with_name("candidate")
    home.root.rename(live)
    try:
        shutil.copytree(live, home.root)
        pair.write_config(prior, prior.cfg, prior.data, workers, False)
        fixture.write_private(prior.bridge / "integration.json", json.dumps({
            "executable": str(previous_psyche), "executableSha256": fixture.digest(previous_psyche),
        }))
        with prior.running():
            fixture.require(prior.action(prior.lookup)["receipt"] == retained["digest"],
                            "previous producer lost the single-digest receipt")
            reopened = prior.action(pair.command("reconcile", adoptionKey=pair.KEY))
            fixture.require(reopened["receipt"] == retained["pair"],
                            "previous producer lost the pair receipt")
            for name, path in paths.items():
                fixture.require(prior.operator("verify", "--receipt", path) == verified[name],
                                f"previous reader does not verify the {name} receipt")
            before = prior.operator("pair-host-count")
            fixture.require(prior.count() == 1 and before["counts"] == [1, 1]
                            and pair.count_attempts(prior) == 2,
                            "previous pair entered a worker or created an attempt")
    finally:
        shutil.rmtree(home.root)
        live.rename(home.root)
    with home.running():
        fixture.require(home.action(home.lookup)["receipt"] == retained["digest"]
                        and home.action(pair.command("reconcile", adoptionKey=pair.KEY))["receipt"]
                        == retained["pair"] and home.operator("pair-host-count")["counts"] == [1, 1],
                        "returning to the candidate pair changed a retained receipt or entry count")
    pair.report("previous-pair-reads-candidate-receipts",
                receipts={name: value["receiptId"] for name, value in verified.items()},
                candidateWorkerAdmission=advertised.get("workerAdmission"),
                previousWorkerAdmission=before.get("workerAdmission"),
                previousIssuer=fixture.digest(previous_coven), previousConsumer=fixture.digest(previous_psyche),
                entries={"digest": 1, "pair": [1, 1]}, attempts=2)


def qualify(home, daemon, workers, case, lane):
    advertised = interrupt.prepare(home, workers, lane)
    pair.report("advertised", case=case, profile=lane.profile, workerAdmission=advertised.get("workerAdmission"),
                entries=advertised["counts"])
    dispatch, reply, attempt, held = run(home, daemon, case, lane)
    if case == "race":
        completed(home, workers, lane, dispatch, reply, attempt, advertised)
    else:
        withheld(home, workers, case, lane, dispatch, reply, attempt, held, advertised)


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    for name in ("previous-coven", "previous-psyche"):
        cli.add_argument(f"--{name}", type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--case", required=True, choices=("before", "between", "race", "rollback"))
    cli.add_argument("--expectation", choices=("none", "mismatch"), default="none",
                     help="stop the original pair, or the outcome profile's failing pair")
    args = cli.parse_args()
    if (args.case == "rollback") != bool(args.previous_coven and args.previous_psyche):
        cli.error("the rollback case, and only it, needs both previous binaries")
    lane = interrupt.Lane(args.expectation == "mismatch")
    pair.report("binary-identities", case=args.case,
                sha256={key: fixture.digest(value) for key, value in vars(args).items() if isinstance(value, Path)})
    workers = {"digest": args.digest, "verifier": args.verifier}
    with tempfile.TemporaryDirectory(prefix="psyche-stop-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, args.coven, args.psyche)
        home.setup()
        if args.case == "rollback":
            rollback(home, workers, args.previous_coven, args.previous_psyche)
            return
        with home.running() as daemon:
            qualify(home, daemon, workers, args.case, lane)


if __name__ == "__main__":
    main()
