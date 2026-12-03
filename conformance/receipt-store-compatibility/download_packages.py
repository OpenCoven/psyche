"""Verify #31 delivery/run provenance and download the two pinned archives for offline replay."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

REPO = "OpenCoven/psyche"
HISTORICAL_ID = 15364037023
HISTORICAL_RUN = 46391520744
HISTORICAL_SHA256 = "a97c6942f1a25eebfa8b1413b86f6b0d922eb59b05760705a1ba8ca20d26c6d8"
HISTORICAL_SOURCE = "786076b22c6ccd648d920660c7c74ffb2d8126ad"
HISTORICAL_ASSEMBLY = 141757820680
RELEASE_ID = 467332492
RELEASE_TAG = "receipt-reader-archives-v1"
# Original Actions artifact ID -> retained GitHub release asset ID and original ZIP size.
RELEASE_ASSETS = {15364037023: (825841413, 16728160), 15387143068: (825841758, 16728209)}


def check(ok, message):
    if not ok:
        raise ValueError(message)


def get(endpoint):
    return json.loads(subprocess.check_output(["gh", "api", "--hostname", "github.com", f"repos/{REPO}/{endpoint}"]))


def retained_release(landed):
    release = get(f"releases/tags/{RELEASE_TAG}")
    check(release["id"] == RELEASE_ID and release["tag_name"] == RELEASE_TAG and not release["draft"],
          "retained release identity mismatch")
    ref = get(f"git/ref/tags/{RELEASE_TAG}")["object"]
    check(ref["type"] == "commit" and ref["sha"] == landed, "archive tag differs from delivered squash")
    return release


def verify_producer(artifact_id, run_id, source):
    run = get(f"actions/runs/{run_id}")
    check(run["id"] == run_id and run["head_sha"] == source and run["path"] == ".github/workflows/native-npm-smoke.yml"
          and run["repository"]["full_name"] == REPO, "package producer differs from pinned revision or workflow")
    if artifact_id == HISTORICAL_ID:
        # Its packages assembled successfully. The Windows rejection is an original #79 control.
        assembly = get(f"actions/jobs/{HISTORICAL_ASSEMBLY}")
        check(assembly["run_id"] == run_id and assembly["head_sha"] == source
              and assembly["name"] == "Assemble both npm sets and seed the rollback stores"
              and assembly["conclusion"] == "success", "historical package assembly was not successful")
    else:
        check(run["conclusion"] == "success", "package producer has not qualified the exact revision")
    return run["conclusion"]


def fetch(artifact_id, run_id, digest, destination, source, release=None):
    name = "native-npm-replay-" + source
    receipt = {"id": artifact_id, "run": run_id, "name": name, "sha256": digest, "source": source}
    if release is None:
        info = get(f"actions/artifacts/{artifact_id}")
        check(info["id"] == artifact_id and not info["expired"] and info["digest"] == "sha256:" + digest
              and info["workflow_run"]["id"] == run_id, "archive ID, digest, expiry or run mismatch")
        check(info["name"] == name, "package archive name/source mismatch")
        endpoint = f"actions/artifacts/{artifact_id}/zip"
        headers = []
        receipt["transport"] = "actions"
        size = info["size_in_bytes"]
    else:
        asset_id, size = RELEASE_ASSETS[artifact_id]
        matches = [asset for asset in release["assets"] if asset["id"] == asset_id]
        check(len(matches) == 1, "retained asset ID missing or ambiguous")
        asset = matches[0]
        check(asset["state"] == "uploaded" and asset["name"] == f"{artifact_id}.zip"
              and asset["size"] == size and asset["digest"] == "sha256:" + digest,
              "retained asset name, size or digest mismatch")
        endpoint = f"releases/assets/{asset_id}"
        headers = ["-H", "Accept: application/octet-stream"]
        receipt.update(transport="release", release_id=RELEASE_ID, asset_id=asset_id)
    receipt["producer_conclusion"] = verify_producer(artifact_id, run_id, source)
    with destination.open("xb") as file:
        subprocess.run(["gh", "api", "--hostname", "github.com", *headers,
                        f"repos/{REPO}/{endpoint}"], stdout=file, check=True)
    check(destination.stat().st_size == size and hashlib.sha256(destination.read_bytes()).hexdigest() == digest,
          "downloaded archive size or digest mismatch")
    return receipt


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pins", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--historical", action="store_true")
    parser.add_argument("--archive-source", choices=("actions", "release"), default="actions",
                        help="select the original Actions artifacts or the pinned retained release")
    args = parser.parse_args(argv)
    pins = json.loads(args.pins.read_bytes())
    for k in ("landed", "package_source", "archive_sha256"):
        check(type(pins[k]) is str and re.fullmatch("[0-9a-f]{%d}" % (64 if k == "archive_sha256" else 40), pins[k]),
              f"invalid {k}")
    for k in ("artifact_id", "producer_run", "main_push_run"):
        check(type(pins[k]) is int and pins[k] > 0, f"invalid {k}")
    pr = get("pulls/31")
    check(pr["merged"] and pr["base"]["ref"] == "main" and pr["merge_commit_sha"] == pins["landed"]
          and pins["package_source"] in (pr["head"]["sha"], pins["landed"]), "#31 merge and exact head differ from supplied pins")
    delivered = get("git/commits/" + pins["landed"])
    head = get("git/commits/" + pr["head"]["sha"])
    check(len(delivered["parents"]) == 1 and delivered["tree"]["sha"] == head["tree"]["sha"],
          "delivered squash differs from reviewed package tree")
    run = get(f"actions/runs/{pins['main_push_run']}")
    check(run["event"] == "push" and run["head_branch"] == "main" and run["head_sha"] == pins["landed"]
          and run["path"] == ".github/workflows/ci.yml" and run["conclusion"] == "success",
          "main push proof does not qualify the delivered commit")
    jobs = get(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100")
    rust = {"Rust checks (" + host + "-latest)" for host in ("ubuntu", "macos", "windows")}
    g2 = {j["name"] for j in jobs["jobs"] if j["conclusion"] == "success" and
          any(s["name"] == "G2 evidence relationships" and s["conclusion"] == "success" for s in j["steps"])}
    check(rust <= g2, "missing native main-push G2 relationship evidence")
    check(not args.out.exists(), "archive output already exists")
    release = retained_release(pins["landed"]) if args.archive_source == "release" else None
    # Publish both verified files and their common provenance only after the whole request succeeds.
    with tempfile.TemporaryDirectory(dir=args.out.parent) as temp:
        staged = Path(temp) / "verified"
        staged.mkdir(mode=0o700)
        reports = [fetch(pins["artifact_id"], pins["producer_run"], pins["archive_sha256"],
                         staged / "delivered.zip", pins["package_source"], release)]
        if args.historical:
            reports.append(fetch(HISTORICAL_ID, HISTORICAL_RUN, HISTORICAL_SHA256, staged / "historical.zip",
                                 HISTORICAL_SOURCE, release))
        (staged / "provenance.json").write_text(json.dumps({"pins": pins, "artifacts": reports}, indent=2) + "\n",
                                                encoding="utf-8")
        staged.rename(args.out)


if __name__ == "__main__":
    main()
