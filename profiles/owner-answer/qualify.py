"""Exercise one reviewed, pinned owner_decision test binary in disposable homes."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import signal
import subprocess
import sys
import tempfile
import time


def checksum(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def executable_identity(exe, expected):
    def fingerprint():
        metadata = exe.lstat()
        return metadata.st_dev, metadata.st_ino, metadata.st_size, metadata.st_mtime_ns, metadata.st_ctime_ns

    try:
        initial = fingerprint()
        if exe.is_symlink() or not exe.is_file() or checksum(exe) != expected:
            raise SystemExit("executable SHA-256 mismatch")
        if fingerprint() != initial:
            raise SystemExit("executable changed while hashing")
        return initial
    except OSError:
        raise SystemExit("executable unavailable") from None


def check_executable(exe, expected, identity):
    if executable_identity(exe, expected) != identity:
        raise SystemExit("executable changed during qualification")


def preflight(exe, expected, destination):
    try:
        if not exe.is_absolute() or exe.is_symlink() or not exe.is_file() or not os.access(exe, os.X_OK):
            raise SystemExit("require an absolute path to a regular executable")
        identity = executable_identity(exe, expected)
        parent = destination.parent.resolve(strict=True)
        info = parent.stat()
        if (not destination.is_absolute() or os.path.lexists(destination)
                or not parent.is_dir() or info.st_uid != os.getuid() or info.st_mode & 0o077
                or Path.cwd() in (parent, *parent.parents) or not os.access(parent, os.W_OK | os.X_OK)):
            raise SystemExit("require a new destination under a private directory outside the checkout")
        return identity
    except (OSError, RuntimeError):
        raise SystemExit("cannot inspect executable or destination") from None


def source_identity(expected=None):
    def git(*args):
        return subprocess.check_output(["git", "--no-optional-locks", *args], text=True,
                                       stderr=subprocess.DEVNULL).strip()

    try:
        if git("rev-parse", "--show-prefix") or git("status", "--porcelain", "--untracked-files=all"):
            raise SystemExit("require a clean source at the repository root")
        source, tree = git("rev-parse", "HEAD", "HEAD^{tree}").splitlines()
    except (OSError, ValueError, subprocess.CalledProcessError):
        raise SystemExit("cannot inspect source") from None
    if expected is not None and (source, tree) != expected:
        raise SystemExit("source changed during qualification")
    return source, tree


REQUIRED = {
    "cold_process_cohort", "crash_matrix", "interrupted_host_and_settlement", "vectors",
    "fresh_reader_explains_each_disposition_without_client_state",
    "final_slot_and_all_retained_decisions_survive_competing_writers",
    "model::all_answer_use_acknowledgement_and_revocation_orders_follow_the_same_model",
    "bounded_discovery_reports_size_and_preserves_capacity",
}


def environment(home):
    return {"HOME": home, "TMPDIR": home, "PATH": "/usr/bin:/bin"}


def listing_digest(exe):
    try:
        with tempfile.TemporaryDirectory() as home, tempfile.TemporaryFile() as output:
            subprocess.run([exe, "--list"], cwd=home, env=environment(home), timeout=30,
                           stdout=output, stderr=subprocess.STDOUT, check=True)
            output.seek(0)
            data = output.read(128 * 1024 + 1)
            lines = data.decode("ascii").splitlines()
    except (OSError, UnicodeError, subprocess.SubprocessError):
        raise SystemExit("invalid owner test listing") from None
    names = {line[:-6] for line in lines[:-2] if re.fullmatch(r"\w+(?:::\w+)*: test", line)}
    if (len(data) > 128 * 1024 or not REQUIRED <= names or len(names) != len(lines) - 2
            or lines[-2:] != ["", f"{len(names)} tests, 0 benchmarks"]):
        raise SystemExit("invalid owner test listing")
    return hashlib.sha256(data).hexdigest()


def sync_directory(directory):
    handle = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(handle)
    finally:
        os.close(handle)


def runtime_info():
    # This describes the test host. Compiler provenance belongs to the separate build log.
    return dict(system=platform.system(), machine=platform.machine(), release=platform.release(),
                python=platform.python_version(), implementation=platform.python_implementation())


def run(exe, expected, destination):
    identity = preflight(exe, expected, destination)
    source, tree = source_identity()
    listing = listing_digest(exe)
    check_executable(exe, expected, identity)
    try:
        destination.mkdir(mode=0o700)
    except OSError:
        raise SystemExit("cannot create fresh destination") from None
    sync_directory(destination.parent)
    marker = destination / "INCOMPLETE"
    marker.touch(exist_ok=False)
    sync_directory(destination)
    collect(exe, expected, destination, identity, source, tree, listing)
    sync_directory(destination)
    marker.unlink()
    sync_directory(destination)


def persist(stream):
    stream.flush()
    os.fsync(stream.fileno())


def record_interruption(destination, index, reason, log):
    receipt = dict(index=index, reason=reason, sha256=checksum(log))
    with (destination / "interrupted.json").open("x", encoding="ascii") as output:
        output.write(json.dumps(receipt, sort_keys=True) + "\n")
        persist(output)
    sync_directory(destination)
    raise SystemExit(f"pass {index}: {reason}. Preserve this directory and restart in a fresh one.") from None


def check_start(index, before, previous_end):
    if index >= 32_768:
        raise SystemExit("campaign pass capacity exceeded")
    if index and not 0 <= before - previous_end <= 5_000_000_000:
        raise SystemExit(f"campaign discontinuity before pass {index}")


def collect(exe, expected, destination, identity, source, tree, listing):
    with (destination / "manifest.jsonl").open("xb") as manifest:
        index, previous, start, after = 0, None, None, None
        while start is None or after - start < 3_600_000_000_000:
            source_identity((source, tree))
            check_executable(exe, expected, identity)
            log = destination / f"{index:05}.log"
            with tempfile.TemporaryDirectory() as home, log.open("xb") as output:
                env = dict(environment(home), PROPTEST_RNG_SEED=str(index))
                before = time.monotonic_ns()
                check_start(index, before, after)
                if index == 10:
                    start = before
                try:
                    result = subprocess.run(
                        [exe, "--test-threads=1", "--nocapture"],
                        env=env, cwd=home, timeout=300, stdout=output, stderr=subprocess.STDOUT,
                    )
                    after = time.monotonic_ns()
                except (subprocess.TimeoutExpired, KeyboardInterrupt, OSError) as failure:
                    if isinstance(failure, subprocess.TimeoutExpired):
                        reason = "timeout"
                    elif isinstance(failure, KeyboardInterrupt):
                        reason = "interrupted"
                    else:
                        reason = "launch_failed"
                    persist(output)
                    record_interruption(destination, index, reason, log)
                persist(output)
                if output.tell() > 1024**2:
                    record_interruption(destination, index, "oversized_log", log)
                if not 0 < after - before <= 300_000_000_000:
                    record_interruption(destination, index, "invalid_duration", log)
            utc = time.time_ns()
            source_identity((source, tree))
            check_executable(exe, expected, identity)
            row = dict(
                version=2, listing=listing, seed=index, threads=1, timeout=300,
                complete=result.returncode == 0 and start is not None and after - start >= 3_600_000_000_000,
                source=source, tree=tree, binary=expected, previous=previous,
                index=index, start=before, end=after, utc=utc,
                code=result.returncode, sha256=checksum(log),
            )
            if not index:
                row["runtime"] = runtime_info()
            line = (json.dumps(row, sort_keys=True) + "\n").encode()
            if len(line) > 4096 or manifest.tell() + len(line) > 16 * 1024**2:
                raise SystemExit("manifest capacity exceeded")
            manifest.write(line)
            persist(manifest)
            sync_directory(destination)
            previous = hashlib.sha256(line).hexdigest()
            print(index, result.returncode, (after - before) / 1e9, previous, flush=True)
            if result.returncode:
                raise SystemExit("failed cohort")
            index += 1


if __name__ == "__main__":
    os.umask(0o077)
    if len(sys.argv) != 4:
        raise SystemExit("usage: qualify.py EXECUTABLE SHA256 NEW_DIRECTORY")
    binary, pin, dest = sys.argv[1:]
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    try:
        run(Path(binary), pin, Path(dest))
    except (KeyboardInterrupt, OSError):
        raise SystemExit("qualification interrupted or storage unavailable. Preserve output and restart.") from None
