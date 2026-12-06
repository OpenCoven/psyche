"""Qualify the separately enrolled installed macOS digest and verifier workers."""

import argparse
import copy
from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile

import qualify_installed as fixture

PROFILE = "coven.psyche.two-lane-digest.v1"
EXTENSION = "psyche.automation.two-lane.v1"
KEY = "dispatch:pair:one"


def command(op, **fields):
    return {"action": f"coven.automations.psyche.{op}.v1", "profile": PROFILE, **fields}


def report(observation, **fields):
    print(json.dumps({"observation": observation, **fields}, sort_keys=True), flush=True)


def write_config(home, target, data, workers, allow_fresh):
    fixture.write_config(target, data, home.sock, home.public_pin, allow_fresh=allow_fresh)
    lines = [f'[extensions."{EXTENSION}"]']
    for role, path in workers.items():
        lines.append(f"{role}Executable = {json.dumps(str(path))}")
    for role, path in workers.items():
        lines += [
            f'[extensions."{EXTENSION}".enrollment.{role}]',
            f'id = "qualify:{role}:v1"',
            f'executableDigest = "sha256:{fixture.digest(path)}"',
        ]
    fixture.write_private(target, target.read_text() + "\n".join(lines) + "\n")


def count_attempts(home):
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as db:
        return db.execute("SELECT count(*) FROM automation_attempts").fetchone()[0]


def expect_refusal(home, request, code):
    status, reply = home.action_response(request)
    error = reply.get("error") or reply.get("reason") or {}
    fixture.require(status != 200 and error.get("code") == code,
                    f"expected {code}, observed HTTP {status} {error}")
    report("producer-refusal", code=code, http=status, attempts=count_attempts(home))


def snap(home, dest):
    dest.mkdir(mode=0o700)
    for name in ("automation.sqlite3", "automation-pair-host.sqlite3"):
        original = (home.data / name).as_uri() + "?mode=ro"
        with (closing(sqlite3.connect(original, uri=True)) as src,
              closing(sqlite3.connect(dest / name)) as dst):
            src.backup(dst)
        (dest / name).chmod(0o600)


def digest_json(value):
    # The fixed test fixture uses ASCII object keys and no floating-point values.
    encoded = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return "sha256:" + hashlib.sha256(encoded.encode()).hexdigest()


def verify_assignments(home, packet, result):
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
        runtime["descriptorDigest"] == {
            "algorithm": "sha256", "canonicalization": "jcs-rfc8785",
            "value": digest_json(descriptor).removeprefix("sha256:"),
        },
        "signed descriptor differs from the expected worker grants and enrollments",
    )
    uri = (home.data / "automation-pair-host.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as database:
        rows = database.execute(
            "SELECT c.role, c.attempt, e.observation, r.result FROM claims c "
            "JOIN entries e USING(execution, role) JOIN results r USING(execution, role) "
            "WHERE c.execution = ? ORDER BY c.role",
            (result["executionId"],),
        ).fetchall()
    fixture.require(len(rows) == 2, "host ledger does not contain both worker observations")
    dependency = None
    for (role, attempt, observation, stored_result), worker, retained in zip(rows, workers, result["workers"]):
        entry = json.loads(observation)
        fixture.require(
            json.loads(stored_result) == retained and attempt == invocation["attemptId"]
            and role == entry["role"] == worker["role"] == retained["role"],
            "host entry or result differs from the original attempt's worker result",
        )
        assignment = {
            key: invocation[key] for key in (
                "profile", "producerInstance", "attemptId", "invocationKey", "requestDigest", "bindingDigest",
            )
        }
        assignment.update(executionId=result["executionId"], invocationDigest=invocation["integrity"]["value"],
                          worker=worker, dependency=dependency)
        fixture.require(
            retained["entryDigest"] == digest_json(entry)
            and retained["assignmentDigest"] == digest_json(assignment),
            "signed result differs from the independently read entry or expected assignment",
        )
        dependency = digest_json(retained)
    report("independent-host-records-and-grants", attempt=invocation["attemptId"], workers=workers)


def qualify(home, workers, lose_dispatch_ack):
    baseline = home.provision()
    definition = copy.deepcopy(baseline)
    definition["id"] = "pair"
    definition["authority"]["psycheRequest"] = {
        "profile": PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
    }
    create = {"action": "coven.automations.definition.create.v1",
              "adoptionKey": "create:pair:v1", "definition": definition}
    changed = copy.deepcopy(create)
    changed["adoptionKey"] += ":scope-change"
    changed["definition"]["authority"]["scopes"][0]["path"] = "ungranted.txt"
    expect_refusal(home, changed, "VALIDATION_FAILED")
    home.action(create)
    dispatch = command("dispatch", automationId="pair", expectedRevision=1, adoptionKey=KEY)
    expect_refusal(home, dispatch, "CAPABILITY_UNSUPPORTED")
    fixture.require(count_attempts(home) == home.count() == 0, "unsupported host entered a worker")
    write_config(home, home.cfg, home.data, workers, True)
    advertised = home.operator("pair-host-count")
    fixture.require(advertised["counts"] == [0, 0], "worker ledger already has entries")

    authorized = home.project / "psyche-input.txt"
    fixture.write_private(authorized, fixture.TEXT + " changed")
    expect_refusal(home, dispatch, "VALIDATION_FAILED")
    fixture.require(count_attempts(home) == 0 and home.operator("pair-host-count")["counts"] == [0, 0],
                    "changed project bytes created an attempt or entered a worker")
    fixture.write_private(authorized, fixture.TEXT)

    if lose_dispatch_ack:
        home.unread(dispatch)
        fixture.require(
            count_attempts(home) == 1 and home.operator("pair-host-count")["counts"] == [1, 1],
            "lost acknowledgment changed the attempt or worker counts",
        )
        write_config(home, home.cfg, home.data, workers, False)
        home.daemon("restart")
        pending = home.action(command("reconcile", adoptionKey=KEY))
        fixture.require(
            pending["disposition"] == "result_available" and pending["receipt"] is None,
            "restart lost the retained result or reported a receipt before settlement",
        )
        accepted = home.action(dispatch)
        fixture.require(
            accepted["result"] == pending["result"],
            "dispatch replay returned a different retained result",
        )
        report("lost-ack-recovered-before-settlement", freshAdmission=False, entries=[1, 1],
               attempt=pending["attemptId"])
    else:
        accepted = home.action(dispatch)
    packet, result = accepted["packet"], accepted["result"]
    expected = "sha256:" + hashlib.sha256(fixture.TEXT.encode()).hexdigest()
    fixture.require(
        packet["invocation"]["profile"] == PROFILE
        and packet["invocation"]["workerEnrollment"] == advertised["workerEnrollment"]
        and packet["executionBinding"]["runtime"]["descriptorVersion"] == "sha256-then-verify.1"
        and packet["executionBinding"]["capabilities"]["granted"] == ["analysis.read"]
        and result["outputDigest"] == expected
        and [evidence["role"] for evidence in result["workers"]] == ["digest", "verifier"]
        and result["workers"][1]["predecessorDigest"] == expected
        and result["workers"][0]["entryDigest"] != result["workers"][1]["entryDigest"]
        and result["workers"][0]["assignmentDigest"] != result["workers"][1]["assignmentDigest"],
        "worker results or authority do not correlate",
    )
    fixture.require(home.operator("pair-host-count")["counts"] == [1, 1] and count_attempts(home) == 1,
                    "expected two entries and one producer attempt")
    fixture.require(home.action(dispatch) == accepted, "exact replay returned a different observation")
    verify_assignments(home, packet, result)
    changed_result = copy.deepcopy(result)
    changed_result["workers"][1]["predecessorDigest"] = "sha256:" + "0" * 64
    expect_refusal(home, command("settle", adoptionKey=KEY, result=changed_result),
                   "ADOPTION_REPLAY_MISMATCH")
    receipt = home.action(command("settle", adoptionKey=KEY, result=result))
    receipt_path = home.root / "receipt.json"
    fixture.write_private(receipt_path, json.dumps(receipt))
    verified = home.operator("verify", "--receipt", receipt_path)
    fixture.require(verified["result"] == result, "terminal receipt did not verify")
    report("paired-result", attempts=count_attempts(home), entries=[1, 1],
           attempt=packet["invocation"]["attemptId"], execution=result["executionId"],
           receipt=verified["receiptId"], enrollment=advertised["workerEnrollment"],
           result=result)

    write_config(home, home.cfg, home.data, workers, False)
    home.daemon("restart")
    reopened = home.action(command("reconcile", adoptionKey=KEY))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt,
                    "restart changed the original pair result or receipt")
    fixture.require(home.operator("pair-host-count")["counts"] == [1, 1] and count_attempts(home) == 1,
                    "restart entered a worker or created another attempt")
    home.daemon("stop")
    restored_data = home.root / "restored"
    snap(home, restored_data)
    restored_config = home.root / "restored.toml"
    write_config(home, restored_config, restored_data, workers, False)
    restored = home.operator("verify", "--receipt", receipt_path, config=restored_config)
    fixture.require(restored == verified and home.operator("pair-host-count", config=restored_config)["counts"] == [1, 1],
                    "compatible backup changed the signed result or observed counts")
    report("verified-after-restart-and-restore", freshAdmission=False, entries=[1, 1],
           receipt=restored["receiptId"], attempt=packet["invocation"]["attemptId"])


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for name in ("coven", "psyche", "digest", "verifier"):
        cli.add_argument(f"--{name}", required=True, type=lambda path: Path(path).resolve(strict=True))
    cli.add_argument("--lose-dispatch-ack", action="store_true",
                     help="drop the dispatch response and restart before settlement")
    args = cli.parse_args()
    with tempfile.TemporaryDirectory(prefix="psyche-pair-", dir="/tmp") as root:
        home = fixture.Home(Path(root).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running():
            qualify(home, {"digest": args.digest, "verifier": args.verifier}, args.lose_dispatch_ack)


if __name__ == "__main__":
    main()
