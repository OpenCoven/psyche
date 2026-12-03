"""Verify #31 delivery/run provenance and download the two pinned archives for offline replay."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

REPO = "OpenCoven/psyche"
HISTORICAL_ID = 15364037023
HISTORICAL_RUN = 46391520744
HISTORICAL_SHA256 = "a97c6942f1a25eebfa8b1413b86f6b0d922eb59b05760705a1ba8ca20d26c6d8"


def check(ok, message):
    if not ok:
        raise ValueError(message)


def get(endpoint):
    return json.loads(subprocess.check_output(["gh", "api", "--hostname", "github.com", f"repos/{REPO}/{endpoint}"]))


def fetch(artifact_id, run_id, digest, destination, source=None):
    info = get(f"actions/artifacts/{artifact_id}")
    check(info["id"] == artifact_id and not info["expired"] and info["digest"] == "sha256:" + digest
          and info["workflow_run"]["id"] == run_id, "archive ID, digest, expiry or run mismatch")
    if source:
        check(info["name"] == "native-npm-replay-" + source, "package archive name/source mismatch")
        run = get(f"actions/runs/{run_id}")
        check(run["head_sha"] == source and run["path"] == ".github/workflows/native-npm-smoke.yml"
              and run["conclusion"] == "success" and run["repository"]["full_name"] == REPO,
              "package producer has not qualified the exact revision")
    with destination.open("xb") as file:
        subprocess.run(["gh", "api", "--hostname", "github.com", f"repos/{REPO}/actions/artifacts/{artifact_id}/zip"],
                       stdout=file, check=True)
    check(hashlib.sha256(destination.read_bytes()).hexdigest() == digest, "downloaded archive digest mismatch")
    return {"id": artifact_id, "run": run_id, "name": info["name"], "sha256": digest}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pins", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--historical", action="store_true")
    args = parser.parse_args()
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
    args.out.mkdir(mode=0o700)
    reports = [fetch(pins["artifact_id"], pins["producer_run"], pins["archive_sha256"],
                     args.out / "delivered.zip", pins["package_source"])]
    if args.historical:
        reports.append(fetch(HISTORICAL_ID, HISTORICAL_RUN, HISTORICAL_SHA256, args.out / "historical.zip"))
    (args.out / "provenance.json").write_text(json.dumps({"pins": pins, "artifacts": reports}, indent=2) + "\n",
                                               encoding="utf-8")


if __name__ == "__main__":
    main()
