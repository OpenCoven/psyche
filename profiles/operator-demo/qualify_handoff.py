#!/usr/bin/env python3
"""Check the config-only operator handoff against independently retained native evidence."""

import argparse
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess

from replay import evidence


def require(condition, message):
    if not condition:
        raise ValueError(message)


def inspect(config, *args):
    command = ["psyche", "--config", config, "verification", *args]
    return json.loads(subprocess.check_output(command, timeout=30, stderr=subprocess.PIPE))


def operator_handoff(config):
    """This operator receives only the configuration and the published CLI on PATH."""
    listing = inspect(config, "list")
    require(listing["next_after"] is None and len(listing["entries"]) == 2, "Expected two registrations")
    histories = {}
    for entry in listing["entries"]:
        evidence(entry)
        report = inspect(config, "history", entry["verification_id"])
        require(report["summary"] == entry, "History and list summaries differ")
        require(entry["verification_id"] not in histories, "Duplicate verification")
        histories[entry["verification_id"]] = report
    return histories


def audit_session(session):
    with sqlite3.connect((session / "data/psyche.sqlite3").as_uri() + "?mode=ro", uri=True) as db:
        logical_digest = hashlib.sha256("\n".join(db.iterdump()).encode()).hexdigest()
    native = {}
    for kind in ("acknowledged", "lost-ack"):
        lane = session / kind
        require((lane / "native/effects").read_bytes() == b"submit\n", f"{kind}: handler witness changed")
        receipt = (lane / "receipt.bin").read_bytes()
        journal = (lane / "native/.psyche/runtime/events.ndjson").read_bytes()
        require(b'"receipt":' + receipt in journal, f"{kind}: receipt absent from native journal")
        context = json.loads((lane / "context.json").read_bytes())
        native[kind] = dict(task_id=context["task_id"], action_id=context["action_id"],
                            receipt_digest="sha256:" + hashlib.sha256(receipt).hexdigest(),
                            journal_digest="sha256:" + hashlib.sha256(journal).hexdigest())
    return logical_digest, native


def verify_handoff(config):
    session = config.parent
    before = audit_session(session)
    histories = operator_handoff(config)
    require(audit_session(session) == before, "Inspection changed the logical store or native evidence")
    for kind, proof in before[1].items():
        reports = [r for r in histories.values() if r["registration"]["action_id"] == proof["action_id"]]
        require(len(reports) == 1, f"{kind}: discovery missed the native action")
        report = reports[0]
        original, current, observations = report["registration"], report["summary"], report["observations"]
        require(original["task_id"] == proof["task_id"] and original["observation_count"] == 0
                and original["missing_evidence"] == ["receipt", "binding", "signature"]
                and original["original_receipt_digest"] is None and original["code"] == "recovery_required",
                f"{kind}: initial registration differs")
        require(all(v["redispatch"] is False for v in [original, *observations, current]), "Redispatch enabled")
        require(current["original_receipt_digest"] == proof["receipt_digest"], "Original receipt changed")
        if kind == "acknowledged":
            expected = [("unknown", "recovery_required"), ("denied", "untrusted_issuer"),
                        ("verified", "binding_verified"), ("quarantine", "conflicting_evidence")]
            require(observations[0]["missing_evidence"] == ["receipt"] and current["quarantine_count"] == 1
                    and current["original_code"] == "binding_verified"
                    and observations[2]["receipt_digest"] == proof["receipt_digest"], "Lost verified original")
        else:
            expected = [("unknown", "reconciliation_required")]
            require(current["native_outcome"] == "ambiguous" and current["quarantine_count"] == 0
                    and current["original_code"] == "reconciliation_required", "Lost native ambiguity")
        require(current["observation_count"] == len(expected)
                and [(o["sequence"], o["result"], o["code"]) for o in observations]
                == [(i, result, code) for i, (result, code) in enumerate(expected, 1)]
                and (current["result"], current["code"]) == expected[-1], f"{kind}: history differs")
        print(json.dumps(dict(case=kind, verification_id=current["verification_id"],
                              decisions=[o["code"] for o in observations], original_code=current["original_code"],
                              receipt_digest=proof["receipt_digest"], journal_digest=proof["journal_digest"],
                              native_handler_calls=1, redispatch=False)))
    print("PASS  Configuration-only handoff preserved both journals, witnesses, and the logical store.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", required=True, type=Path)
    verify_handoff(parser.parse_args().config.resolve(strict=True))
