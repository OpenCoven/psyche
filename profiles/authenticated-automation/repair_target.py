"""Offline controls for #213. Only fixed repository fixtures are ever executed."""
import hashlib
import subprocess
import sys
from pathlib import Path

BASE = """def covered(intervals):
    return sum(end - start for start, end in intervals)
"""
WRONG = """def covered(intervals):
    total = 0
    last = None
    for start, end in sorted(intervals):
        left = start if last is None else max(last, start)
        total += max(0, end - left)
        last = end
    return total
"""
FIXED = WRONG.replace("last = end", "last = max(left, end)")
CHECK = """from coverage_length import covered
from itertools import product
spans = [(a, b) for a in range(-2, 4) for b in range(a, 4)]
for group in [(), *((span,) for span in spans), *product(spans, repeat=3)]:
    oracle = set().union(*(range(a, b) for a, b in group))
    if covered(group) != len(oracle):
        print("coverage mismatch", group)
        raise SystemExit(1)
print("passed", 1 + len(spans) + len(spans)**3)
"""


def digest(text):
    return "sha256:" + hashlib.sha256(text.encode("utf-8")).hexdigest()


def exercise(root: Path):
    """Create a fresh disposable Git repository and check the exact replacement bytes."""
    root.mkdir(mode=0o700)
    env = {"HOME": str(root), "PATH": "/usr/bin:/bin", "GIT_CONFIG_NOSYSTEM": "1"}

    def git(*args):
        subprocess.run(["git", *args], env=env, cwd=root, check=True, timeout=15,
                       capture_output=True)

    git("init", "--template=")
    module = root / "coverage_length.py"
    check = root / "check.py"
    check.write_bytes(CHECK.encode())
    module.write_bytes(BASE.encode())
    git("add", "coverage_length.py", "check.py")
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
        "commit", "-m", "Reproduce interval double counting")
    results = {}
    for source in (BASE, WRONG, FIXED):
        module.write_bytes(source.encode())
        # No external patch, worker output, receipt or caller path is evaluated.
        out = subprocess.run([sys.executable, "-E", "-s", "-S", "-B", "check.py"],
                             env=env, cwd=root, capture_output=True, timeout=15)
        passed = out.returncode == 0 and out.stdout == b"passed 9283\n"
        failed = out.returncode == 1 and out.stdout.startswith(b"coverage mismatch ")
        if out.stderr or not (passed if source == FIXED else failed):
            raise RuntimeError("unexpected fixture verification result")
        if module.read_bytes() != source.encode() or check.read_bytes() != CHECK.encode():
            raise RuntimeError("fixture changed during verification")
        results[digest(source)] = out.stdout.decode().strip()
    git("restore", "coverage_length.py")
    git("diff", "--exit-code", "HEAD")
    return results
