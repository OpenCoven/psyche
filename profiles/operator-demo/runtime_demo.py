"""Optional installed replay using the previously qualified, pinned Coven build."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

COVEN = "87677d1d55ab9207739b83598ad53a873ee0f28c"
COVEN_SHA = "422412c96a5a606fd6c4e1d474ae80db81696bf1f19e050c20a4735f701499de"
QUALIFIER_SHA = "f53a9edae08789c7fca7abec51c0253dec07419c4174e5aa4d9657e6584295f8"


def digest(path):
    hashed = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            hashed.update(block)
    return hashed.hexdigest()


def run_subscriber(psyche, coven, qualifier):
    if digest(coven) != COVEN_SHA or digest(qualifier) != QUALIFIER_SHA:
        raise ValueError("Coven subscriber binary or qualifier differs from the pinned #1884 evidence")
    profile = Path(__file__).resolve().parents[1] / "authenticated-automation/qualify_installed.py"
    command = [sys.executable, "-B", qualifier, "--profile", profile, "--coven", coven, "--psyche", psyche]
    result = subprocess.run(command, check=True, capture_output=True, timeout=180)
    if len(result.stdout) > 8192:
        raise ValueError("Coven subscriber returned an oversized report")
    observed = json.loads(result.stdout)
    return subscriber_chapter(observed, digest(psyche))


def subscriber_chapter(observed, psyche_digest):
    expected = {
        "sequences": [1, 2, 3], "hostCounts": [0, 1], "expired": "CURSOR_EXPIRED",
        "foreign": "ADOPTION_REPLAY_MISMATCH", "reset": "same_prefix",
        "covenSha256": COVEN_SHA, "psycheSha256": psyche_digest,
    }
    if any(observed.get(key) != value for key, value in expected.items()):
        raise ValueError("Installed subscriber did not reproduce the pinned evidence")
    for key, pattern in (
        ("receipt", r"receipt-[0-9a-f]{32}"),
        ("execution", r"psyche-execution:[0-9A-Z]{26}"),
        ("stream", r"sha256:[0-9a-f]{64}"),
    ):
        if not re.fullmatch(pattern, observed[key]):
            raise ValueError("Unexpected installed reference identifier")
        expected[key] = observed[key]
    return {
        "title": "Installed Coven subscriber",
        "source": COVEN,
        "command": 'python3 -B "$COVEN_QUALIFIER" --profile profiles/authenticated-automation/qualify_installed.py --coven "$COVEN" --psyche "$PSYCHE"',
        "evidence": expected,
    }
