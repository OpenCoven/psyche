"""Publish the `Delivery lane` status on every open pull request to main.

Runs from default-branch code only. It reads pull-request metadata and writes
commit statuses. It never checks out, imports or executes a proposed tree.
"""

import json
import os
import re
import subprocess
import sys

REPO = "OpenCoven/psyche"
BASE_REF = "main"
LABEL = "g2-delivery-lane"
CONTEXT = "Delivery lane"
SHA = re.compile(r"[0-9a-f]{40}")
MAX_DESCRIPTION = 140


class LaneError(Exception):
    pass


def _pull(raw):
    """Normalize one REST pull object, or return None when it is not ours to judge."""
    base = raw.get("base") or {}
    head = raw.get("head") or {}
    base_repo = (base.get("repo") or {}).get("full_name")
    head_repo = (head.get("repo") or {}).get("full_name")
    if base.get("ref") != BASE_REF or base_repo != REPO:
        return None
    sha = head.get("sha")
    if not isinstance(sha, str) or not SHA.fullmatch(sha):
        return {"number": raw.get("number"), "invalid": True}
    labels = {label.get("name") for label in raw.get("labels") or []}
    return {
        "number": int(raw["number"]),
        "sha": sha,
        "same_repo": head_repo == REPO,
        "labelled": LABEL in labels,
        "invalid": False,
    }


def evaluate(raw_pulls):
    """Return (decisions, errors) for the open pull requests to main.

    A pull request with an unusable head cannot receive a status. It is reported
    as an error so the run fails, while every other head is still updated.
    """
    judged = [pull for pull in (_pull(raw) for raw in raw_pulls) if pull is not None]
    errors = [f"pull request #{pull['number']} has an invalid head SHA" for pull in judged if pull["invalid"]]
    pulls = [pull for pull in judged if not pull["invalid"]]
    holders = sorted(pull["number"] for pull in pulls if pull["labelled"] and pull["same_repo"])
    decisions = []
    for pull in sorted(pulls, key=lambda item: item["number"]):
        if not pull["same_repo"]:
            state, text = "failure", f"Only {REPO} branches can hold the delivery lane"
        elif len(holders) > 1:
            state, text = "failure", "Lane contested: " + ", ".join(f"#{n}" for n in holders) + ". Keep one label."
        elif not holders:
            state, text = "failure", f"No holder. Add {LABEL} before rebasing to deliver."
        elif holders[0] == pull["number"]:
            state, text = "success", "This pull request holds the delivery lane"
        else:
            state, text = "failure", f"Lane held by #{holders[0]}. Wait for it to merge or release."
        decisions.append((pull["sha"], state, text[:MAX_DESCRIPTION], pull["number"]))
    return decisions, errors


def _gh(*args):
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout


def open_pulls():
    out = _gh("api", "--paginate", f"repos/{REPO}/pulls?state=open&base={BASE_REF}&per_page=100", "--jq", ".[]")
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def publish(decisions, target_url):
    for sha, state, description, number in decisions:
        _gh("api", "--method", "POST", f"repos/{REPO}/statuses/{sha}",
            "-f", f"context={CONTEXT}", "-f", f"state={state}",
            "-f", f"description={description}", "-f", f"target_url={target_url}")
        print(f"#{number} {sha[:12]} {state}: {description}")


def main():
    target_url = os.environ.get("RUN_URL", "")
    if not target_url.startswith(f"https://github.com/{REPO}/actions/runs/"):
        raise LaneError("RUN_URL must name this repository's workflow run")
    decisions, errors = evaluate(open_pulls())
    publish(decisions, target_url)
    for error in errors:
        print(f"delivery lane: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (LaneError, subprocess.CalledProcessError) as error:
        print(f"delivery lane: {error}", file=sys.stderr)
        sys.exit(1)
