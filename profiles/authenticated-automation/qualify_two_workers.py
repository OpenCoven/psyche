"""Run #98's legacy boundary or its proposed, owner-pending two-worker acceptance test."""

import argparse
import copy
import hashlib
import json
import re
import sqlite3
import tempfile
from contextlib import closing
from pathlib import Path

import qualify_installed as fixture


PAIR_PROFILE = "coven.psyche.two-lane-digest.v1"
ROLES = ("digest", "verify")


def counts(home):
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as connection:
        attempts = connection.execute("SELECT count(*) FROM automation_attempts").fetchone()[0]
    return {"producerAttempts": attempts, "hostEntries": home.count()}


def report(observation, **fields):
    print(json.dumps({"observation": observation, **fields}, sort_keys=True), flush=True)


def register(home, definition, expected):
    return home.action(
        {
            "action": "coven.automations.definition.create.v1",
            "definition": definition,
            "adoptionKey": "create:" + definition["id"],
        },
        expected,
    )


def legacy_gate(home, definition):
    changed = copy.deepcopy(definition)
    changed["id"] = "dependent-read-only-workers"
    authority = changed["authority"]
    lane = {
        "operation": "sha256",
        "capabilities": authority["capabilities"],
        "scopes": authority["scopes"],
    }
    authority["psycheRequest"]["lanes"] = [
        dict(lane, id="digest", dependsOn=[]),
        dict(lane, id="verify", dependsOn=["digest"]),
    ]
    for stage in ("first-delivery", "after-restart"):
        if stage == "after-restart":
            home.daemon("restart")
        code = register(home, changed, 400)
        observed = counts(home)
        fixture.require(code == "VALIDATION_FAILED", "unexpected legacy refusal")
        fixture.require(observed == {"producerAttempts": 0, "hostEntries": 0}, "refusal entered a worker")
        report(stage, code=code, counts=observed)


def settle_and_reopen(home, key, dispatch, expected_entries):
    expected_counts = {"producerAttempts": 1, "hostEntries": expected_entries}
    fixture.require(counts(home) == expected_counts, "unexpected admission or host entry count")
    packet = dispatch["packet"]
    result = dispatch["result"]
    expected_digest = "sha256:" + hashlib.sha256(fixture.TEXT.encode()).hexdigest()
    fixture.require(result["outputDigest"] == expected_digest, "public input digest disagrees")
    fixture.require(home.action(fixture.command("lookup", adoptionKey=key))["packet"] == packet, "another packet")
    receipt = home.action(fixture.command("settle", adoptionKey=key, result=result))
    fixture.write_config(home.cfg, home.data, home.sock, home.public_pin, allow_fresh=False)
    home.daemon("restart")
    reopened = home.action(fixture.command("reconcile", adoptionKey=key))
    fixture.require(reopened["result"] == result and reopened["receipt"] == receipt, "retained result or receipt changed")
    fixture.require(counts(home) == expected_counts, "recovery entered a worker")
    path = home.root / "terminal.json"
    fixture.write_private(path, json.dumps(receipt))
    home.daemon("stop")
    verified = home.operator("verify", "--receipt", path)
    fixture.require(
        verified.get("status") == "verified"
        and verified.get("result") == result
        and verified.get("receiptId") == receipt["baseReceipt"]["receiptId"],
        "offline verification did not recover the original signed terminal result",
    )
    report(
        "verified-after-restart", counts=expected_counts, freshAdmission=False,
        attempt=packet["invocation"]["attemptId"], execution=result["executionId"],
        receipt=verified["receiptId"], digest=expected_digest,
    )


def worker_observations(home, packet_path, packet, result, authority):
    page = home.operator("worker-observations", "--packet", packet_path)
    fixture.require(
        page.get("status") == "observed" and page.get("attemptId") == packet["invocation"]["attemptId"]
        and page.get("executionId") == result["executionId"], "uncorrelated host observations",
    )
    rows = page["observations"]
    fixture.require(tuple(row["role"] for row in rows) == ROLES, "expected one observation from each dependent worker")
    worker_ids = [row["workerAttemptId"] for row in rows]
    fixture.require(
        all(isinstance(value, str) and value for value in worker_ids) and len(set(worker_ids)) == 2
        and result["workerAttemptIds"] == worker_ids, "result does not bind two distinct worker attempts",
    )
    observation_digests = [row["observationDigest"] for row in rows]
    fixture.require(
        all(isinstance(value, str) and re.fullmatch("sha256:[0-9a-f]{64}", value) for value in observation_digests)
        and len(set(observation_digests)) == 2 and result["workerObservationDigests"] == observation_digests,
        "signed result does not bind both host observations",
    )
    fixture.require(
        all(row["bindingDigest"] == packet["invocation"]["bindingDigest"] for row in rows)
        and rows[1]["decision"] == "verified"
        and rows[0]["capabilities"] == authority["capabilities"] and rows[0]["scopes"] == authority["scopes"]
        and rows[1]["capabilities"] == [] and rows[1]["scopes"] == []
        and rows[1]["predecessorAttemptId"] == worker_ids[0]
        and rows[0]["outputDigest"] == rows[1]["inputDigest"] == result["outputDigest"],
        "host observations do not bind grants and verified predecessor output",
    )
    return rows


def proposed_gate(home, definition):
    changed = copy.deepcopy(definition)
    changed["id"] = "bounded-digest-verify"
    changed["authority"]["psycheRequest"] = {
        "profile": PAIR_PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
    }
    # A refusal here is the expected first unmet condition on the signed digest-only pair.
    try:
        register(home, changed, 200)
    except RuntimeError:
        report("registration-failed", counts=counts(home))
        raise
    key = "dispatch:bounded-digest-verify"
    dispatch = home.action(fixture.command("dispatch", automationId=changed["id"], expectedRevision=1, adoptionKey=key))
    packet = dispatch["packet"]
    result = dispatch["result"]
    path = home.root / "packet.json"
    fixture.write_private(path, json.dumps(packet))
    original = worker_observations(home, path, packet, result, changed["authority"])
    settle_and_reopen(home, key, dispatch, 2)
    fixture.require(
        worker_observations(home, path, packet, result, changed["authority"]) == original,
        "read-only host observations changed after recovery",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--coven", required=True, type=Path)
    parser.add_argument("--psyche", required=True, type=Path)
    parser.add_argument("--require-two-workers", action="store_true", help="require the proposed profile to execute and recover both workers")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="p98-", dir="/tmp") as temp:
        home = fixture.Home(Path(temp).resolve(), args.coven.resolve(strict=True), args.psyche.resolve(strict=True))
        home.setup()
        with home.running():
            original = home.provision()
            fixture.require(isinstance(original, dict), "fixture must provide the original installed definition")
            fixture.require(counts(home) == {"producerAttempts": 0, "hostEntries": 0}, "expected a clean admission baseline")
            legacy_gate(home, original)
            if args.require_two_workers:
                proposed_gate(home, original)
            else:
                settle_and_reopen(home, fixture.KEY, home.action(home.dispatch), 1)


if __name__ == "__main__":
    main()
