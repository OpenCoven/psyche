"""Qualify the real release transport with Actions artifacts unavailable on this runner."""

import argparse
from pathlib import Path
import subprocess
import tempfile
from unittest.mock import patch

import download_packages as downloads


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pins", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    command = ["--pins", str(args.pins), "--historical", "--archive-source", "release"]
    run = subprocess.run
    corrupt = True
    corrupted = False
    historical_asset, _ = downloads.RELEASE_ASSETS[downloads.HISTORICAL_ID]

    def simulate_outage(argv, **kwargs):
        nonlocal corrupted
        if argv[:2] == ["gh", "api"] and "/actions/artifacts/" in argv[-1]:
            raise AssertionError("Actions artifact endpoint unavailable in retained-archive qualification")
        result = run(argv, **kwargs)
        if corrupt and argv[-1].endswith(f"/releases/assets/{historical_asset}"):
            # The ZIP starts with PK. Alter the real response while preserving its length.
            sink = kwargs["stdout"]
            sink.seek(0)
            sink.write(b"!")
            corrupted = True
        return result

    with patch.object(subprocess, "run", side_effect=simulate_outage):
        with tempfile.TemporaryDirectory() as tmp:
            refused = Path(tmp) / "packages"
            try:
                downloads.main(command + ["--out", str(refused)])
            except ValueError as exc:
                if str(exc) != "downloaded archive size or digest mismatch":
                    raise
            else:
                raise AssertionError("modified historical ZIP was accepted")
            if not corrupted or refused.exists():
                raise AssertionError("corruption control failed to withhold the complete package set")
        print("Modified release archive refused before installation; no packages published.", flush=True)
        corrupt = False
        downloads.main(command + ["--out", str(args.out)])
        print("Both retained archives verified with Actions artifact endpoints denied.", flush=True)


if __name__ == "__main__":
    main()
