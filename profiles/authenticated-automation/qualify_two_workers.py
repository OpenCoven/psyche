"""Check the legacy profile and the first, producer-owned registration gate for #98."""

import argparse
import copy
import hashlib
import json
import sqlite3
import tempfile
from contextlib import closing
from pathlib import Path

import qualify_installed as fixture


PAIR_PROFILE = "coven.psyche.two-lane-digest.v1"
CLEAN = {"producerAttempts": 0, "hostEntries": 0}


def counts(home):
    database = (home.home / "coven.sqlite3").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as connection:
        attempts = connection.execute("SELECT count(*) FROM automation_attempts").fetchone()[0]
    return {"producerAttempts": attempts, "hostEntries": home.count()}


def report(observation, **fields):
    print(json.dumps({"observation": observation, **fields}, sort_keys=True), flush=True)


def registration(definition):
    return {
        "action": "coven.automations.definition.create.v1",
        "definition": definition,
        "adoptionKey": "create:" + definition["id"],
    }


def read_definition(home, definition_id):
    status, lookup = home.action_response({"action": "coven.automations.definition.get.v1", "id": definition_id})
    fixture.require(status == 200, "definition lookup failed")
    return lookup["event"]["payload"]


def verify_registration(home, definition, response, expected_outcome):
    result = response["result"]
    fixture.require(
        response.get("accepted") is True and result.get("outcome") == expected_outcome,
        "producer did not create or replay the original definition",
    )
    retained = read_definition(home, definition["id"])
    routine = retained["routine"]
    fixture.require(
        retained["revision"] == result["result"]["revision"] == 1
        and routine["id"] == definition["id"] and routine["familiarId"] == definition["familiarId"]
        and all(routine["authority"][key] == value for key, value in definition["authority"].items()),
        "retained definition differs from the requested identity, grants or operation",
    )


def verify_refusal(home, request, response, stage):
    key_kinds = ("original-key", "fresh-key") if stage == "after-restart" else ("original-key",)
    for key_kind in key_kinds:
        if key_kind == "fresh-key":
            # A replayed refusal alone does not exercise the restarted validator.
            fresh = dict(request, adoptionKey=request["adoptionKey"] + ":after-restart")
            response = home.action_response(fresh)
        status, reply = response
        reason = reply.get("error") or reply.get("reason") or {}
        fixture.require(
            status == 400 and isinstance(reason, dict) and reason.get("code") == "VALIDATION_FAILED",
            f"unexpected registration response (HTTP {status})",
        )
        definition_id = request["definition"]["id"]
        fixture.require(read_definition(home, definition_id)["routine"] is None, "refused definition was stored")
        observed = counts(home)
        fixture.require(observed == CLEAN, "refusal created an attempt or entered a host")
        report(stage, subject=definition_id, key=key_kind, code=reason["code"], http=status, counts=observed)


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
    # A different automation ID must itself be accepted. A different unknown
    # field demonstrates that the HTTP refusal vocabulary is generic.
    renamed = copy.deepcopy(definition)
    renamed["id"] = "unchanged-read-only-control"
    typo = copy.deepcopy(definition)
    typo["id"] = "unknown-field-control"
    typo["authority"]["psycheRequest"]["unknownField"] = True
    for stage in ("first-delivery", "after-restart"):
        if stage == "after-restart":
            home.daemon("restart")
        expected = "replayed" if stage == "after-restart" else "committed"
        status, response = home.action_response(registration(renamed))
        fixture.require(status == 200, "producer refused the renamed but otherwise unchanged control")
        verify_registration(home, renamed, response, expected)
        for item in (typo, changed):
            request = registration(item)
            verify_refusal(home, request, home.action_response(request), stage)


def single_worker_control(home):
    key = fixture.KEY
    dispatch = home.action(home.dispatch)
    expected_counts = {"producerAttempts": 1, "hostEntries": 1}
    fixture.require(counts(home) == expected_counts, "unexpected admission or host entry count")
    packet = dispatch["packet"]
    result = dispatch["result"]
    expected_digest = "sha256:" + hashlib.sha256(fixture.TEXT.encode()).hexdigest()
    fixture.require(result["outputDigest"] == expected_digest, "public input digest disagrees")
    fixture.require(home.action(fixture.command("lookup", adoptionKey=key))["packet"] == packet, "another packet")
    packet_file = home.root / "packet.json"
    fixture.write_private(packet_file, json.dumps(packet))
    from_host = home.operator("lookup", "--packet", packet_file)
    fixture.require(from_host.get("result") == result, "host readback differs from the dispatch result")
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


def proposed_registration(home, definition):
    changed = copy.deepcopy(definition)
    changed["id"] = "bounded-digest-verify"
    changed["authority"]["psycheRequest"] = {
        "profile": PAIR_PROFILE, "operation": "sha256-then-verify", "text": fixture.TEXT,
    }
    request = registration(changed)
    outcomes = []
    for stage in ("first-delivery", "after-restart"):
        if stage == "after-restart":
            home.daemon("restart")
        status, reply = home.action_response(request)
        observed = counts(home)
        fixture.require(observed == CLEAN, "registering a definition created an attempt or entered a worker")
        if status == 200:
            expected = "replayed" if stage == "after-restart" else "committed"
            verify_registration(home, changed, reply, expected)
            outcome = "registered"
        else:
            verify_refusal(home, request, (status, reply), stage)
            outcome = "definition-rejected"
        outcomes.append(outcome)
        report(stage, profile=PAIR_PROFILE, outcome=outcome, http=status, counts=observed)
    fixture.require(outcomes[0] == outcomes[1], "registration outcome changed after restart")
    return outcomes[0] == "registered"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--coven", required=True, type=Path)
    parser.add_argument("--psyche", required=True, type=Path)
    parser.add_argument(
        "--require-pair-registration", action="store_true",
        help="also require producer registration of the proposed profile (exit 3 for the observed schema refusal)",
    )
    args = parser.parse_args()
    coven = args.coven.resolve(strict=True)
    psyche = args.psyche.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="p98-", dir="/tmp") as temp:
        home = fixture.Home(Path(temp).resolve(), coven, psyche)
        home.setup()
        with home.running():
            original = home.provision()
            fixture.require(counts(home) == CLEAN, "expected a clean admission baseline")
            legacy_gate(home, original)
            single_worker_control(home)
    if args.require_pair_registration:
        with tempfile.TemporaryDirectory(prefix="p98-", dir="/tmp") as temp:
            home = fixture.Home(Path(temp).resolve(), coven, psyche)
            home.setup()
            with home.running():
                registered = proposed_registration(home, home.provision())
        if not registered:
            return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
