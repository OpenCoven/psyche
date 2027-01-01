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


def preflight(exe, expected, destination):
    try:
        if not exe.is_absolute() or exe.is_symlink() or not exe.is_file() or not os.access(exe, os.X_OK):
            raise SystemExit("require an absolute path to a regular executable")
        if checksum(exe) != expected:
            raise SystemExit("executable SHA-256 mismatch")
        parent = destination.parent.resolve(strict=True)
        info = parent.stat()
        if (not destination.is_absolute() or os.path.lexists(destination)
                or not parent.is_dir() or info.st_uid != os.getuid() or info.st_mode & 0o077
                or Path.cwd() in (parent, *parent.parents) or not os.access(parent, os.W_OK | os.X_OK)):
            raise SystemExit("require a new destination under a private directory outside the checkout")
    except (OSError, RuntimeError):
        raise SystemExit("cannot inspect executable or destination") from None


def run(exe, expected, destination):
    preflight(exe, expected, destination)
    def git(*args):
        return subprocess.check_output(["git", *args], text=True).strip()

    if git("status", "--porcelain"):
        raise SystemExit("require a clean source")
    source = git("rev-parse", "HEAD")
    tree = git("rev-parse", "HEAD^{tree}")
    try:
        destination.mkdir(mode=0o700)
    except OSError:
        raise SystemExit("cannot create fresh destination") from None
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
    if len(sys.argv) != 4:
        raise SystemExit("usage: qualify.py EXECUTABLE SHA256 NEW_DIRECTORY")
    binary, pin, dest = sys.argv[1:]
    run(Path(binary), pin, Path(dest))
