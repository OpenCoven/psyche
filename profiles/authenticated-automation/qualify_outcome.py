"""Qualify one authenticated terminal verifier failure on the installed macOS pair."""

import argparse
import copy
from contextlib import closing, contextmanager
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile

import qualify_installed as fixture
import qualify_pair as pair

PROFILE = "coven.psyche.two-lane-digest.v2"
VERSION = "sha256-then-verify.2"
EXTENSION = "psyche.automation.two-lane.v2"
RESULT = "psyche.automation.two-lane-result.v2"
WORKER_OUTCOME = "psyche.automation.worker-outcome.v1"
KEY = "dispatch:outcome:one"
INDETERMINATE_EXIT = 4
FAILED_OUTCOME = {
    "disposition": "failed",
    "partialFailures": [{"step": "verifier", "reason": "expectation_mismatch", "recovered": False}],
    "recoveryDisposition": "not_required",
}
SUCCEEDED_OUTCOME = {"disposition": "succeeded", "recoveryDisposition": "not_required"}
report = pair.report


def sha(text):
    return "sha256:" + hashlib.sha256(text.encode()).hexdigest()


def command(op, **fields):
    return {"action": f"coven.automations.psyche.{op}.v1", "profile": PROFILE, **fields}


def write_config(home, target, data, workers, allow_fresh, *, outcome):
    """Enrolls the original pair and, only when asked, the outcome profile beside it."""
    pair.write_config(home, target, data, workers, allow_fresh)
    if not outcome:
        return
    lines = [f'[extensions."{EXTENSION}"]']
    for role, path in workers.items():
        lines.append(f"{role}Executable = {json.dumps(str(path))}")
    for role, path in workers.items():
        lines += [
            f'[extensions."{EXTENSION}".enrollment.{role}]',
            f'id = "qualify:{role}:v2"',
            f'executableDigest = "sha256:{fixture.digest(path)}"',
        ]
    fixture.write_private(target, target.read_text() + "\n".join(lines) + "\n")


def counts(home, config=None):
    return home.operator("pair-host-count", "--profile", PROFILE, config=config)["counts"]


def producer(home, key):
    """Reads the producer's own durable rows for one adoption key without the daemon."""
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as db:
        attempts = db.execute(
            "SELECT a.id, a.state, a.failure_class, r.status FROM automation_attempts a "
            "JOIN automation_runs r ON r.id = a.run_id WHERE a.adoption_key = ?",
            (key,),
        ).fetchall()
        total = db.execute("SELECT count(*) FROM automation_attempts").fetchone()[0]
        runs = db.execute("SELECT count(*) FROM automation_runs").fetchone()[0]
    return {"attempts": attempts, "total": total, "runs": runs}


def ledger(data, execution):
    uri = (data / "automation-pair-host.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as database:
        return database.execute(
            "SELECT c.role, c.attempt, e.observation, r.result FROM claims c "
            "JOIN entries e USING(execution, role) JOIN results r USING(execution, role) "
            "WHERE c.execution = ? ORDER BY c.role",
            (execution,),
        ).fetchall()


def verify_outcome(home, packet, result, expectation, data=None):
    """Recomputes the aggregate from the signed packet and the independently read ledger."""
    invocation = packet["invocation"]
    enrollment = invocation["workerEnrollment"]
    read_scope = {
        "kind": "filesystem", "root": "project", "path": "psyche-input.txt",
        "access": "read", "recursive": False,
    }
    workers = [
        {"role": "digest", "enrollment": enrollment["digest"],
         "capabilities": ["analysis.read"], "scopes": [read_scope]},
        {"role": "verifier", "enrollment": enrollment["verifier"],
         "capabilities": [], "scopes": []},
    ]
    descriptor = {
        "profile": PROFILE, "runtime": "psyche", "operation": "sha256-then-verify",
        "maxTextBytes": 4096, "workers": workers,
    }
    runtime = packet["executionBinding"]["runtime"]
    fixture.require(
        runtime["descriptorVersion"] == VERSION
        and runtime["descriptorDigest"] == {
            "algorithm": "sha256", "canonicalization": "jcs-rfc8785",
            "value": pair.digest_json(descriptor).removeprefix("sha256:"),
        }
        and packet["executionBinding"]["capabilities"]["granted"] == ["analysis.read"],
        "signed descriptor differs from the two unchanged worker grants",
    )
    rows = ledger(data or home.data, result["executionId"])
    fixture.require(
        [row[0] for row in rows] == ["digest", "verifier"]
        and all(row[1] == invocation["attemptId"] for row in rows),
        "host ledger does not hold exactly one entry per worker on the original attempt",
    )
    entries = [pair.digest_json(json.loads(row[2])) for row in rows]
    fixture.require(entries[0] != entries[1], "both workers report one entry")
    observed = sha(fixture.TEXT)
    failed = expectation != observed

    def assignment(worker, dependency):
        value = {key: invocation[key] for key in (
            "profile", "producerInstance", "attemptId", "invocationKey", "requestDigest", "bindingDigest",
        )}
        value.update(executionId=result["executionId"], invocationDigest=invocation["integrity"]["value"],
                     worker=worker, dependency=dependency)
        return pair.digest_json(value)

    digest_lane = {
        "profile": WORKER_OUTCOME, "outcome": "succeeded", "role": "digest",
        "assignmentDigest": assignment(workers[0], None),
        "outputDigest": observed, "entryDigest": entries[0],
    }
    lane = assignment(workers[1], pair.digest_json(digest_lane))
    verifier_lane = {
        "profile": WORKER_OUTCOME, "outcome": "failed" if failed else "succeeded", "role": "verifier",
        "assignmentDigest": lane, "predecessorDigest": observed, "entryDigest": entries[1],
    }
    expected = {
        "profile": RESULT,
        **{key: invocation[key] for key in ("producerInstance", "invocationKey", "attemptId", "requestDigest")},
        "executionId": result["executionId"], "outputDigest": observed,
        "outcome": verifier_lane["outcome"],
    }
    if failed:
        verifier_lane["failure"] = {
            "code": "expectation_mismatch", "expectedDigest": expectation, "observedDigest": observed,
        }
        expected["failedDependency"] = {"role": "verifier", "assignmentDigest": lane}
    else:
        verifier_lane["outputDigest"] = observed
    expected["workers"] = [digest_lane, verifier_lane]
    fixture.require(expected == result, "aggregate differs from the independent recomputation")
    fixture.require(
        [json.loads(row[3]) for row in rows] == expected["workers"],
        "retained worker outcomes differ from the aggregate's two lanes",
    )
    report("independent-outcomes-and-dependency", attempt=invocation["attemptId"],
           outcomes=[digest_lane["outcome"], verifier_lane["outcome"]],
           failedDependency=expected.get("failedDependency"), entries=entries)
    return expected


def consumer(home, verb, path, config=None):
    reply = subprocess.run(
        [home.psyche, "--config", config or home.cfg, "automation", verb,
         "--receipt" if verb == "verify" else "--packet", path],
        env=home.env, cwd=home.root, capture_output=True, timeout=45, check=False,
    )
    return reply.returncode, json.loads(reply.stdout)


def seed_predecessors(home, workers):
    """Settles one single-digest and one original-pair receipt before any opt-in."""
    baseline = home.provision()
    retained = {}
    result = home.action(home.dispatch)["result"]
    retained["digest"] = home.action(fixture.command("settle", adoptionKey=fixture.KEY, result=result))
    definition = copy.deepcopy(baseline)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = {
        "profile": pair.PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
    }
    home.action({"action": "coven.automations.definition.create.v1",
                 "adoptionKey": "create:pair:v1", "definition": definition})
    write_config(home, home.cfg, home.data, workers, True, outcome=False)
    accepted = home.action(pair.command("dispatch", automationId="pair", expectedRevision=1,
                                        adoptionKey=pair.KEY))
    retained["pair"] = home.action(pair.command("settle", adoptionKey=pair.KEY, result=accepted["result"]))
    verified = {}
    for name, receipt in retained.items():
        path = home.root / f"prior-{name}-receipt.json"
        fixture.write_private(path, json.dumps(receipt))
        verified[name] = home.operator("verify", "--receipt", path)
        fixture.require(verified[name]["status"] == "verified", f"prior {name} receipt did not verify")
    fixture.require(home.count() == 1 and home.operator("pair-host-count")["counts"] == [1, 1],
                    "prior profiles did not each enter once")
    report("pre-opt-in-receipts", receipts={name: value["receiptId"] for name, value in verified.items()},
           digestHostEntries=1, pairEntries=[1, 1])
    return baseline, retained, verified


def qualify(home, workers, baseline, expectation, lose_dispatch_ack):
    observed = sha(fixture.TEXT)
    failed = expectation != observed
    before = producer(home, KEY)
    definition = copy.deepcopy(baseline)
    definition["id"] = "outcome"
    request = {"profile": PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
               "expectedDigest": expectation}
    definition["authority"]["psycheRequest"] = request
    create = {"action": "coven.automations.definition.create.v1",
              "adoptionKey": "create:outcome:v1", "definition": definition}
    for name, change in (
        ("missing", lambda r: r.pop("expectedDigest")),
        ("malformed", lambda r: r.update(expectedDigest="sha256:" + "A" * 64)),
        ("original", lambda r: r.update(profile=pair.PROFILE)),
    ):
        refused = copy.deepcopy(create)
        refused["adoptionKey"] += ":" + name
        change(refused["definition"]["authority"]["psycheRequest"])
        pair.expect_refusal(home, refused, "VALIDATION_FAILED")
    home.action(create)
    dispatch = command("dispatch", automationId="outcome", expectedRevision=1, adoptionKey=KEY)

    # The original pair's enrollment does not admit this profile.
    pair.expect_refusal(home, dispatch, "CAPABILITY_UNSUPPORTED")
    crossed = dict(dispatch, profile=pair.PROFILE)
    pair.expect_refusal(home, crossed, "CAPABILITY_UNSUPPORTED")
    fixture.require(producer(home, KEY) == before, "an unenrolled profile reserved an attempt")
    write_config(home, home.cfg, home.data, workers, True, outcome=True)
    advertised = home.operator("pair-host-count", "--profile", PROFILE)
    fixture.require(advertised["profile"] == PROFILE and advertised["counts"] == [1, 1],
                    "the outcome profile is not advertised over the retained ledger")
    pair.expect_refusal(home, crossed, "CAPABILITY_UNSUPPORTED")
    fixture.require(producer(home, KEY) == before and counts(home) == [1, 1],
                    "a crossed profile reserved an attempt or entered a worker")

    if lose_dispatch_ack:
        home.unread(dispatch)
        fixture.require(counts(home) == [2, 2] and producer(home, KEY)["total"] == before["total"] + 1,
                        "lost acknowledgement changed the attempt or worker counts")
        write_config(home, home.cfg, home.data, workers, False, outcome=True)
        home.daemon("restart")
        pending = home.action(command("reconcile", adoptionKey=KEY))
        fixture.require(pending["disposition"] == "result_available" and pending["receipt"] is None,
                        "restart lost the retained outcome or reported a receipt before settlement")
        accepted = home.action(dispatch)
        fixture.require(accepted["result"] == pending["result"], "dispatch replay returned another outcome")
        report("lost-ack-recovered-before-settlement", freshAdmission=False, entries=[2, 2],
               attempt=pending["attemptId"], outcome=pending["result"]["outcome"])
    else:
        accepted = home.action(dispatch)
    packet, result = accepted["packet"], accepted["result"]
    fixture.require(
        packet["invocation"]["profile"] == PROFILE
        and packet["invocation"]["workerEnrollment"] == advertised["workerEnrollment"]
        and packet["request"] == request,
        "signed packet differs from the registered request or advertised enrollment",
    )
    verify_outcome(home, packet, result, expectation)
    live = producer(home, KEY)
    fixture.require(
        counts(home) == [2, 2] and live["total"] == before["total"] + 1
        and [row[1:] for row in live["attempts"]] == [("started", None, "running")],
        "expected one new entry per worker on one live producer attempt",
    )

    # Exact replay returns the same bytes and enters nothing.
    fixture.require(home.action(dispatch) == accepted, "exact replay returned a different observation")
    packet_path = home.root / "outcome-packet.json"
    fixture.write_private(packet_path, json.dumps(packet))
    status, looked_up = consumer(home, "lookup", packet_path)
    fixture.require(status == 0 and looked_up["status"] == "result_available" and looked_up["result"] == result,
                    "consumer lookup of the exact packet differs")
    fixture.require(counts(home) == [2, 2] and producer(home, KEY) == live, "exact replay had an effect")

    # A changed assignment or dependency never correlates.
    changes = {
        "assignment": lambda r: r["workers"][1].update(assignmentDigest=r["workers"][0]["assignmentDigest"]),
        "dependency": lambda r: r["workers"][0].update(outputDigest="sha256:" + "0" * 64),
        "entry": lambda r: r["workers"][1].update(entryDigest=r["workers"][0]["entryDigest"]),
        "outcome": lambda r: r.update(outcome="succeeded" if failed else "failed"),
    }
    if failed:
        changes["failed-dependency"] = lambda r: r["failedDependency"].update(
            assignmentDigest=r["workers"][0]["assignmentDigest"])
        changes["expectation"] = lambda r: r["workers"][1]["failure"].update(expectedDigest=observed)
    for name, change in changes.items():
        changed = copy.deepcopy(result)
        change(changed)
        pair.expect_refusal(home, command("settle", adoptionKey=KEY, result=changed), "ADOPTION_REPLAY_MISMATCH")
    pair.expect_refusal(home, dict(command("settle", adoptionKey=KEY, result=result), profile=pair.PROFILE),
                        "ADOPTION_REPLAY_MISMATCH")
    pair.expect_refusal(home, dict(dispatch, expectedRevision=2), "ADOPTION_REPLAY_MISMATCH")
    tampered = {}
    for name, change in (
        ("request", lambda p: p["request"].update(expectedDigest=observed if failed else sha("another input"))),
        ("worker", lambda p: p["invocation"]["workerEnrollment"].update(
            verifier=p["invocation"]["workerEnrollment"]["digest"])),
        ("attempt", lambda p: p["invocation"].update(attemptId=p["invocation"]["attemptId"][:-1] + "0")),
    ):
        changed = copy.deepcopy(packet)
        change(changed)
        path = home.root / f"changed-{name}-packet.json"
        fixture.write_private(path, json.dumps(changed))
        for verb in ("lookup", "adopt"):
            status, reply = consumer(home, verb, path)
            fixture.require(status != 0 and "result" not in reply,
                            f"consumer accepted a packet with a changed {name}")
            tampered[f"{verb}:{name}"] = reply["status"]
    fixture.require(counts(home) == [2, 2] and producer(home, KEY) == live,
                    "a changed correlation settled or entered a worker")
    report("changed-correlation-refused", producer=sorted(changes) + ["profile", "revision"],
           consumer=tampered, entries=[2, 2])

    receipt = home.action(command("settle", adoptionKey=KEY, result=result))
    outcome = FAILED_OUTCOME if failed else SUCCEEDED_OUTCOME
    fixture.require(receipt["baseReceipt"]["outcome"] == outcome,
                    "receipt outcome differs from the owner-approved object")
    receipt_path = home.root / "outcome-receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    terminal = "failed" if failed else "succeeded"
    settled = producer(home, KEY)
    fixture.require(
        verified["status"] == "verified" and verified["result"] == result
        and [row[1:] for row in settled["attempts"]] == [(terminal, None, terminal)]
        and settled["attempts"][0][0] == live["attempts"][0][0]
        and (settled["total"], settled["runs"]) == (live["total"], live["runs"]),
        "settlement did not close the original attempt once with a null failure class",
    )
    fixture.require(home.action(command("settle", adoptionKey=KEY, result=result)) == receipt
                    and home.action(dispatch) == accepted and producer(home, KEY) == settled
                    and counts(home) == [2, 2], "settled replay changed the evidence")
    report("terminal-outcome", outcome=result["outcome"], failedDependency=result.get("failedDependency"),
           attempt=packet["invocation"]["attemptId"], execution=result["executionId"],
           receipt=verified["receiptId"], receiptOutcome=outcome, producerAttempt=terminal,
           producerFailureClass=None, entries=[2, 2], result=result)
    return packet, result, receipt, receipt_path, verified, settled, packet_path


def recover(home, workers, expectation, evidence):
    packet, result, receipt, receipt_path, verified, settled, packet_path = evidence
    write_config(home, home.cfg, home.data, workers, False, outcome=True)
    home.daemon("restart")
    reopened = home.action(command("reconcile", adoptionKey=KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt,
                    "restart changed the original outcome or receipt")
    fixture.require(home.operator("verify", "--receipt", receipt_path) == verified
                    and counts(home) == [2, 2] and producer(home, KEY) == settled,
                    "restart entered a worker, changed the receipt or created another attempt")
    verify_outcome(home, packet, result, expectation)
    home.daemon("stop")

    restored = home.root / "restored"
    pair.snap(home, restored)
    restored_config = home.root / "restored.toml"
    write_config(home, restored_config, restored, workers, False, outcome=True)
    fixture.require(home.operator("verify", "--receipt", receipt_path, config=restored_config) == verified
                    and counts(home, restored_config) == [2, 2],
                    "complete restore changed the signed outcome or observed counts")
    verify_outcome(home, packet, result, expectation, data=restored)
    report("verified-after-restart-and-complete-restore", freshAdmission=False, entries=[2, 2],
           receipt=verified["receiptId"], attempt=packet["invocation"]["attemptId"])

    # Without the worker ledger the stored aggregate has no entry evidence: indeterminate.
    # Without the execution store nothing is known about the packet at all. Neither
    # restore verifies the receipt, returns a result or enters a worker.
    observed = {}
    for missing, expected in (("automation-pair-host.sqlite3", ["indeterminate"] * 3),
                              ("automation.sqlite3", None)):
        partial = home.root / ("partial-" + missing.split(".")[0])
        pair.snap(home, partial)
        (partial / missing).unlink()
        config = home.root / (partial.name + ".toml")
        write_config(home, config, partial, workers, False, outcome=True)
        retained = counts(home, config) if missing == "automation.sqlite3" else None
        statuses, exits = [], []
        for verb, path in (("verify", receipt_path), ("lookup", packet_path), ("adopt", packet_path)):
            status, reply = consumer(home, verb, path, config)
            fixture.require(status != 0 and reply["status"] not in ("verified", "result_available")
                            and "result" not in reply,
                            f"incomplete restore answered {verb} with {reply['status']}")
            statuses.append(reply["status"])
            exits.append(status)
        fixture.require(expected is None or (statuses == expected and exits == [INDETERMINATE_EXIT] * 3),
                        f"restore without {missing} answered {statuses}")
        entries = counts(home, config)
        fixture.require(entries == (retained or [0, 0]), "an incomplete restore entered or invented a worker")
        observed[missing] = {"statuses": statuses, "exits": exits, "entries": entries}
    fixture.require(counts(home) == [2, 2], "an incomplete restore reached the live ledger")
    report("incomplete-restore-proves-nothing", missing=observed)


def check_predecessors(home, workers, backup, retained, verified, evidence, previous_coven, previous_psyche):
    """Runs the previous pair on the opted-in stores and on the matched pre-opt-in backup."""
    receipt_path = evidence[3]
    prior = copy.copy(home)
    prior.coven, prior.psyche = previous_coven, previous_psyche
    paths = {name: home.root / f"prior-{name}-receipt.json" for name in retained}

    # The previous consumer has no outcome enrollment key. It still reads the opted-in stores.
    cfg = home.root / "previous-consumer.toml"
    write_config(home, cfg, home.data, workers, False, outcome=False)
    for name, path in paths.items():
        fixture.require(prior.operator("verify", "--receipt", path, config=cfg) == verified[name],
                        f"previous reader no longer verifies the {name} receipt after opt-in")
    status, refused = consumer(prior, "verify", receipt_path, cfg)
    fixture.require(status != 0 and refused["status"] != "verified" and "result" not in refused,
                    "previous reader accepted an outcome-profile receipt")
    status, refused_packet = consumer(prior, "lookup", evidence[6], cfg)
    fixture.require(status != 0 and "result" not in refused_packet,
                    "previous reader accepted an outcome-profile packet")
    fixture.require(prior.operator("pair-host-count", config=cfg)["counts"] == [2, 2],
                    "previous reader changed the worker ledger")

    @contextmanager
    def previous_pair(source):
        # Keep the absolute paths the owner attested. Only this runner's stopped temporary
        # home is replaced by a copy, and the opted-in original is put back afterwards.
        live = home.root.with_name("opted-in")
        home.root.rename(live)
        try:
            shutil.copytree(source or live, home.root)
            write_config(prior, prior.cfg, prior.data, workers, False, outcome=False)
            fixture.write_private(prior.bridge / "integration.json", json.dumps({
                "executable": str(previous_psyche), "executableSha256": fixture.digest(previous_psyche),
            }))
            with prior.running():
                fixture.require(prior.action(prior.lookup)["receipt"] == retained["digest"],
                                "previous producer lost the single-digest receipt")
                reopened = prior.action(pair.command("reconcile", adoptionKey=pair.KEY))
                fixture.require(reopened["receipt"] == retained["pair"],
                                "previous producer lost the original pair receipt")
                for name, path in paths.items():
                    fixture.require(prior.operator("verify", "--receipt", path) == verified[name],
                                    f"previous reader does not verify the {name} receipt")
                yield
        finally:
            shutil.rmtree(home.root)
            live.rename(home.root)

    # The previous pair on a copy of the opted-in home. The outcome definition, attempt and
    # receipt are still stored. It serves the earlier receipts and refuses the outcome key.
    settled = evidence[5]
    with previous_pair(None):
        refusals = {
            "outcome": prior.action(command("reconcile", adoptionKey=KEY), expected=422),
            "outcomeAsOriginalPair": prior.action(pair.command("reconcile", adoptionKey=KEY), expected=409),
            "dispatch": prior.action(
                command("dispatch", automationId="outcome", expectedRevision=1, adoptionKey=KEY), expected=422),
        }
        fixture.require(refusals == {"outcome": "CAPABILITY_UNSUPPORTED",
                                     "outcomeAsOriginalPair": "ADOPTION_REPLAY_MISMATCH",
                                     "dispatch": "CAPABILITY_UNSUPPORTED"},
                        f"previous producer answered the outcome key with {refusals}")
        fixture.require(producer(home, KEY) == settled and prior.count() == 1
                        and prior.operator("pair-host-count")["counts"] == [2, 2],
                        "previous pair changed the outcome attempt or entered a worker")

    # The previous pair on the matched pre-opt-in backup.
    with previous_pair(backup):
        fixture.require(prior.count() == 1 and prior.operator("pair-host-count")["counts"] == [1, 1],
                        "previous readers entered a worker on the matched backup")
    with home.running():
        fixture.require(home.action(home.lookup)["receipt"] == retained["digest"]
                        and home.action(pair.command("reconcile", adoptionKey=pair.KEY))["receipt"] == retained["pair"]
                        and home.action(command("reconcile", adoptionKey=KEY))["receipt"] == evidence[2]
                        and counts(home) == [2, 2],
                        "returning to the candidate pair changed a retained receipt or entry count")
    report("matched-pre-opt-in-predecessors",
           receipts={name: value["receiptId"] for name, value in verified.items()},
           previousIssuer=fixture.digest(previous_coven), previousConsumer=fixture.digest(previous_psyche),
           outcomeReceiptOnPreviousReader=refused["status"],
           outcomePacketOnPreviousReader=refused_packet["status"],
           outcomeKeyOnPreviousProducer=refusals,
           backupEntries={"digest": 1, "pair": [1, 1]})


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    for name in ("previous-coven", "previous-psyche"):
        cli.add_argument(f"--{name}", type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--expectation", choices=("mismatch", "match"), default="mismatch",
                     help="sign an expectation that differs from or equals the digest of the input")
    cli.add_argument("--lose-dispatch-ack", action="store_true",
                     help="drop the dispatch response and restart before settlement")
    args = cli.parse_args()
    if bool(args.previous_coven) != bool(args.previous_psyche):
        cli.error("the predecessor check requires both previous binaries")
    workers = {"digest": args.digest, "verifier": args.verifier}
    expectation = sha("another input") if args.expectation == "mismatch" else sha(fixture.TEXT)
    report("binary-identities",
           sha256={key: fixture.digest(value) for key, value in vars(args).items() if isinstance(value, Path)})
    with tempfile.TemporaryDirectory(prefix="psyche-outcome-", dir="/tmp") as scratch:
        root = Path(scratch).resolve() / "live"
        root.mkdir(mode=0o700)
        home = fixture.Home(root, args.coven, args.psyche)
        home.setup()
        with home.running():
            baseline, retained, verified = seed_predecessors(home, workers)
        # Taken with every process stopped, before the outcome profile is enrolled or defined.
        backup = root.with_name("pre-opt-in")
        shutil.copytree(root, backup)
        with home.running():
            evidence = qualify(home, workers, baseline, expectation, args.lose_dispatch_ack)
            recover(home, workers, expectation, evidence)
        if args.previous_coven:
            check_predecessors(home, workers, backup, retained, verified, evidence,
                               args.previous_coven, args.previous_psyche)


if __name__ == "__main__":
    main()
