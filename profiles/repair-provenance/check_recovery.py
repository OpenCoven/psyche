"""Qualification controls. Takes trusted complete outputs and damages private copies."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile


def check(reader, directory, tip, expected):
    response = subprocess.run([sys.executable, "-I", "-B", "-S", Path(__file__).with_name("replay.py"),
                               reader, directory, tip], capture_output=True, timeout=60)
    if response.returncode != (0 if expected else 5) or json.loads(response.stdout) != (
            expected or {"status": "unverified"}):
        raise AssertionError("unexpected disposition")


def main(reader, root):
    roots = [root / str(i) for i in range(3)]
    summaries = [json.loads((d / "summary.json").read_bytes()) for d in roots]
    for key in ("tip", "reservation", "context", "subject", "executionId", "receiptId"):
        if len({row[key] for row in summaries}) != 3:
            raise AssertionError("shared identity")
    for index, (original, expected) in enumerate(zip(roots, summaries)):
        if expected["report"]["failures"] != [882, 0, 0][index]:
            raise AssertionError("control result changed")
        other = roots[(index + 1) % 3]
        tip = expected["tip"]
        with tempfile.TemporaryDirectory() as temp:
            scratch = Path(temp)
            # No config, database, result summary or original issuer home.
            for name in ("origin", "100", "101", "102", "103"):
                filename = name + ".json"
                (scratch / filename).write_bytes((original / filename).read_bytes())
            check(reader, scratch, tip, expected)
            check(reader, scratch, summaries[(index + 1) % 3]["tip"], None)
            for name in ("origin", "100", "101", "102", "103"):
                file = scratch / (name + ".json")
                saved = file.read_bytes()
                file.unlink()
                check(reader, scratch, tip, None)
                file.write_bytes((other / file.name).read_bytes())
                check(reader, scratch, tip, None)
                file.write_bytes(saved)
            origin = scratch / "origin.json"
            for field in ("packet", "receipt", "program", "host", "view"):
                altered = json.loads((original / origin.name).read_bytes())
                altered[field] = {} if field in ("host", "view") else "sha256:" + "0"*64
                origin.write_text(json.dumps(altered, separators=(",", ":"), sort_keys=True) + "\n")
                check(reader, scratch, tip, None)
            print(index, "one reconstruction and 16 refusals")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
