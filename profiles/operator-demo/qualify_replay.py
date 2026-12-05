#!/usr/bin/env python3
"""Compare the exported presenter timeline with a fresh operator readback."""
import argparse
from pathlib import Path

from qualify_handoff import audit_session, operator_handoff, require
from replay import evidence
from view import read_record


def qualify(recording, config):
    record = read_record(recording)
    require(record["complete"] is True, "Expected a complete demo recording")
    cases = record["cases"]
    require([case["id"] for case in cases] == ["acknowledged", "lost-ack"], "Unexpected demo cases")
    before = audit_session(config.parent)
    reports = operator_handoff(config)
    require(audit_session(config.parent) == before, "Reading changed the saved evidence")
    for case in cases:
        steps = case["steps"]
        registration, current = steps[0]["evidence"], steps[-1]["evidence"]
        require(current["verification_id"] in reports, "Recording does not match the saved session")
        history = reports[current["verification_id"]]
        require(evidence(history["registration"]) == registration and evidence(history["summary"]) == current,
                "Recorded registration or final decision differs from the saved session")
        observations = [step["evidence"] for step in steps if " verification supply " in step["command"]]
        observed = [evidence(row) for row in history["observations"]]
        require(len(observations) == len(observed), "The recorded observation count differs")
        for row, check in zip(observations, observed):
            # A supply response is the current summary. Its count identifies the
            # stored observation, whose candidate digest is a separate field.
            require(row["observation_count"] == check["sequence"]
                    and all(row[key] == check[key] for key in ("result", "code", "redispatch", "missing_evidence")),
                    "A recorded evidence decision differs")
        require(all(step["handler_calls"] == 1 for step in steps), "The independent witness changed")
        require(current["original_receipt_digest"] == before[1][case["id"]]["receipt_digest"],
                "The recorded original receipt differs from the native receipt")
        print(f"{case['id']}: {current['verification_id']} {current['code']} at one observed execution")

    private = (str(config.parent), str(Path.home()), "PRIVATE KEY", "fixture-credentials.json")
    content = recording.read_text(encoding="utf-8")
    require(not any(value in content for value in private), "Recording exposed private session data")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--recording", required=True, type=Path)
    parser.add_argument("--config", required=True, type=Path)
    args = parser.parse_args()
    qualify(args.recording, args.config.resolve(strict=True))
