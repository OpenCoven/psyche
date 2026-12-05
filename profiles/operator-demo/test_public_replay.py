"""Negative checks against a genuine recording, using synthetic markers only."""
from copy import deepcopy
from pathlib import Path
import sys

from replay import validate_record
from view import read_record


def check(record):
    for path in (
        ("private_key",), ("build",), ("cases", 0, "id"),
        *(("cases", 0, "steps", 0, key) for key in ("command", "title", "handler_calls")),
        *(("cases", 0, "steps", 0, "evidence", key)
          for key in ("task_id", "action_id", "verification_id", "signature", "code", "missing_evidence")),
        *((("runtime", "evidence", key) for key in ("stream", "receipt", "token")) if "runtime" in record else ()),
    ):
        candidate = deepcopy(record)
        target = candidate
        for key in path[:-1]:
            target = target[key]
        target[path[-1]] = "synthetic-private-marker"
        try:
            validate_record(candidate)
        except ValueError as error:
            assert "synthetic-private-marker" not in str(error)
        else:
            raise AssertionError("Unexpected public field accepted")


if __name__ == "__main__":
    check(read_record(Path(sys.argv[1])))
