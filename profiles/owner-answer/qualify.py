"""Exercise one reviewed, pinned owner_decision test binary in disposable homes."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def checksum(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(exe, expected, destination):
    def git(*args):
        return subprocess.check_output(["git", *args], text=True).strip()

    if git("status", "--porcelain") or checksum(exe) != expected:
        raise SystemExit("require a clean source and a matching binary")
    source = git("rev-parse", "HEAD")
    tree = git("rev-parse", "HEAD^{tree}")
    destination.mkdir(mode=0o700)
    with (destination / "manifest.jsonl").open("xb") as manifest:
        index, previous, start = 0, None, None
        while start is None or after - start < 3_600_000_000_000:
            if checksum(exe) != expected:
                raise SystemExit("binary changed")
            log = destination / f"{index:05}.log"
            with tempfile.TemporaryDirectory() as home, log.open("xb") as output:
                env = {"HOME": home, "TMPDIR": home, "PATH": "/usr/bin:/bin",
                       "PROPTEST_RNG_SEED": str(index)}
                before = time.monotonic_ns()
                if index == 10:
                    start = before
                result = subprocess.run(
                    [exe, "--test-threads=1", "--nocapture"],
                    env=env, cwd=home, timeout=300, stdout=output, stderr=subprocess.STDOUT,
                )
                after = time.monotonic_ns()
                output.flush()
                os.fsync(output.fileno())
            row = dict(
                source=source, tree=tree, binary=expected, previous=previous,
                index=index, start=before, end=after, utc=time.time_ns(),
                code=result.returncode, sha256=checksum(log),
            )
            line = (json.dumps(row, sort_keys=True) + "\n").encode()
            manifest.write(line)
            manifest.flush()
            os.fsync(manifest.fileno())
            previous = hashlib.sha256(line).hexdigest()
            print(index, result.returncode, (after - before) / 1e9, previous, flush=True)
            if result.returncode or checksum(exe) != expected:
                raise SystemExit("failed cohort or binary drift")
            index += 1


if __name__ == "__main__":
    os.umask(0o077)
    binary, pin, dest = sys.argv[1:]
    run(Path(binary).resolve(strict=True), pin, Path(dest))
