"""Single-host, operator-invoked delivery controller for OpenCoven/psyche.

The service account owns one provisioned directory on a durable local filesystem.
All transfer, release, merge and recovery operations take its advisory lock.
"""

import argparse
from collections import Counter
import contextlib
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess

REPO = "OpenCoven/psyche"
SHA = re.compile(r"[0-9a-f]{40}")
REQUIRED = {
    "Delivery readiness", "Dependency audit", "Secret guard",
    "npm distribution (Node 20)", "npm distribution (Node 22)",
} | {f"{job} ({host}-latest)" for job in ("Rust checks", "Contributor commands")
     for host in ("ubuntu", "macos", "windows")}


class Refusal(RuntimeError):
    pass


class MergeRejected(Refusal):
    """GitHub explicitly refused this synchronous, exact-head PUT."""


def api(path, *args):
    argv = ["gh", "api", "--hostname", "github.com"]
    merging = path.endswith("/merge") and "--method" in args and "PUT" in args
    if merging:
        argv.append("--include")
    result = subprocess.run([*argv, f"repos/{REPO}/{path}", *args],
                            text=True, capture_output=True, timeout=60)
    if not merging:
        result.check_returncode()
        return json.loads(result.stdout)
    # Only classify terminal HTTP responses from this synchronous request. A
    # transport error, proxy response or malformed payload leaves the intent pending.
    headers, _, body = result.stdout.partition("\n\n")
    status = re.fullmatch(r"HTTP/[0-9.]+ (\d{3})(?: .*?)?", headers.split("\n")[0])
    if status and any(line.lower().startswith("x-github-request-id:") for line in headers.splitlines()):
        code = int(status[1])
        payload = json.loads(body)
        if code in (405, 409) and isinstance(payload, dict) and isinstance(payload.get("message"), str):
            raise MergeRejected(f"GitHub refused the exact-head merge (HTTP {code})")
        if code == 200 and result.returncode == 0 and isinstance(payload, dict):
            if payload.get("merged") is False:
                raise MergeRejected("GitHub returned merged=false (HTTP 200)")
            if payload.get("merged") is True:
                return payload
    raise Refusal("unconfirmed merge response; reconcile the pending operation")


def verify_policy(app_id):
    """Require effective rules on main and independently inspect bypass actors."""
    effective = api("rules/branches/main?per_page=100")
    ids = {r["ruleset_id"] for r in effective if r["ruleset_source"] == REPO}
    protection = api("rulesets/28073073")
    if protection["id"] not in ids or protection["enforcement"] != "active" or protection["bypass_actors"]:
        raise Refusal("original protected delivery rules must apply with no bypass")
    rules = {r["type"]: r.get("parameters", {}) for r in protection["rules"]}
    checks = rules["required_status_checks"]
    contexts = {(r["context"], r.get("integration_id")) for r in checks["required_status_checks"]}
    if (not checks["strict_required_status_checks_policy"]
            or rules["pull_request"]["allowed_merge_methods"] != ["squash"]
            or not {(c, 15368) for c in REQUIRED}.issubset(contexts)
            or ("Delivery lane", app_id) not in contexts):
        raise Refusal("strict G2 checks and the dedicated App lane context must be required")
    for rule in effective:
        if rule["type"] == "update" and rule["ruleset_id"] in ids:
            restriction = api(f"rulesets/{rule['ruleset_id']}")
            actors = restriction["bypass_actors"]
            if (restriction["enforcement"] == "active" and len(actors) == 1
                    and actors[0]["actor_type"] == "Integration" and actors[0]["actor_id"] == app_id
                    and actors[0]["bypass_mode"] == "pull_request"):
                return
    raise Refusal("main requires a separate exclusive App update restriction")


def proposal(number, head):
    pr = api(f"pulls/{number}")
    base = api("branches/main")["commit"]["sha"]
    if (pr["state"] != "open" or pr["draft"] or pr["head"]["sha"] != head
            or pr["head"]["repo"]["full_name"] != REPO or pr["base"]["ref"] != "main"
            or pr["base"]["sha"] != base or not pr["mergeable"]):
        raise Refusal("proposal changed or cannot merge")
    merge = api(f"git/commits/{pr['merge_commit_sha']}")
    tree = api(f"git/commits/{head}")["tree"]["sha"]
    if [p["sha"] for p in merge["parents"]] != [base, head] or merge["tree"]["sha"] != tree:
        raise Refusal("merge preview differs from qualified tree")
    return base, tree


def verify_push(delivered, request):
    if request("branches/main")["commit"]["sha"] != delivered:
        raise Refusal("main no longer matches the recorded delivery")
    for workflow in ("ci.yml", "contributor.yml"):
        listing = request(f"actions/workflows/{workflow}/runs?event=push&branch=main&head_sha={delivered}&per_page=1")
        runs = listing["workflow_runs"]
        if not runs or runs[0]["head_sha"] != delivered or runs[0]["conclusion"] != "success":
            raise Refusal("exact main push qualification is pending or failed")
        jobs = request(f"actions/runs/{runs[0]['id']}/attempts/{runs[0]['run_attempt']}/jobs?per_page=100")
        contributors = {c for c in REQUIRED if c.startswith("Contributor commands")}
        expected = contributors if workflow == "contributor.yml" else REQUIRED - contributors - {"Delivery readiness"}
        rows = jobs["jobs"]
        if jobs["total_count"] != len(rows):
            raise Refusal("incomplete main push job inventory")
        counts = Counter(j["name"] for j in rows)
        passing = {j["name"] for j in rows if j["conclusion"] == "success" and counts[j["name"]] == 1}
        if not expected.issubset(passing):
            raise Refusal("expected main push jobs are absent, ambiguous or unsuccessful")
        if workflow == "ci.yml":
            qualified = {j["name"] for j in rows if j["name"] in passing
                         and any(s["name"] == "G2 evidence relationships" and s["conclusion"] == "success"
                                 for s in j["steps"])}
            if not {c for c in REQUIRED if c.startswith("Rust checks")}.issubset(qualified):
                raise Refusal("main push requires three passing G2 relationship steps")
    statuses = request(f"commits/{delivered}/statuses?per_page=100")
    readiness = next((s for s in statuses if s["context"] == "Delivery readiness"
                      and s["creator"]["login"] == "github-actions[bot]"), {})
    if readiness.get("state") != "success":
        raise Refusal("main push delivery readiness missing")


def operate(db, action, holder, reconcile, *, read_proposal=proposal, request=api):
    row = db.execute("SELECT number, head, base, tree FROM lane WHERE id=1").fetchone()
    if row is None:
        raise Refusal("controller state missing")
    number, head, base, tree = row
    if base is not None:
        if action != "recover":
            raise Refusal("merge outcome pending; recover before any transfer")
        pr = request(f"pulls/{number}")
        if not pr["merged"] or pr["head"]["sha"] != head:
            raise Refusal("merge outcome unresolved; retain holder and reconcile with owner")
        commit = request(f"git/commits/{pr['merge_commit_sha']}")
        if [p["sha"] for p in commit["parents"]] != [base] or commit["tree"]["sha"] != tree:
            raise Refusal("delivered tree or parent differs; retain recovery record")
        verify_push(commit["sha"], request)
        reconcile(None)
        with db:
            db.execute("UPDATE lane SET number=NULL,head=NULL,base=NULL,tree=NULL WHERE id=1")
        return commit["sha"]
    if action == "recover":
        raise Refusal("no pending merge")
    if action in ("transfer", "release"):
        # A failed or interrupted transfer must leave neither participant authorized.
        with db:
            db.execute("UPDATE lane SET number=NULL,head=NULL WHERE id=1")
        reconcile(None)
        if action == "transfer":
            if reconcile(holder) != holder:
                raise Refusal("publisher did not verify selected holder")
            with db:
                db.execute("UPDATE lane SET number=?,head=? WHERE id=1", holder)
        return
    if action != "merge" or holder != (number, head) or reconcile(holder) != holder:
        raise Refusal("merge request does not hold the verified lane")
    base, tree = read_proposal(number, head)
    with db:
        db.execute("UPDATE lane SET base=?,tree=? WHERE id=1", (base, tree))
    try:
        result = request(f"pulls/{number}/merge", "--method", "PUT", "-f", "merge_method=squash", "-f", f"sha={head}")
    except MergeRejected as exc:
        with db:
            db.execute("CREATE TABLE IF NOT EXISTS merge_refusals(number INTEGER, head TEXT, base TEXT, tree TEXT, reason TEXT)")
            db.execute("INSERT INTO merge_refusals VALUES(?,?,?,?,?)", (number, head, base, tree, str(exc)))
            db.execute("UPDATE lane SET base=NULL,tree=NULL WHERE id=1")
        raise
    if result.get("merged") is not True:
        raise Refusal("merge outcome requires reconciliation")
    return operate(db, "recover", None, reconcile, request=request)


def main():
    import fcntl  # The production controller owns one POSIX host.

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["init", "transfer", "release", "merge", "recover"])
    parser.add_argument("--number", type=int)
    parser.add_argument("--head")
    args = parser.parse_args()
    holder = None
    if args.action in ("merge", "transfer"):
        if not args.number or args.number <= 0 or not SHA.fullmatch(args.head or ""):
            parser.error("supply the PR number and exact head SHA")
        holder = args.number, args.head
    directory = Path(os.environ["PSYCHE_DELIVERY_DIRECTORY"]).resolve(strict=True)
    if directory.stat().st_uid != os.getuid() or directory.stat().st_mode & 0o077:
        raise Refusal("provision a private service-owned directory")
    app = int(os.environ["PSYCHE_DELIVERY_APP_ID"])
    if app <= 0 or app == 15368:
        raise Refusal("configure a dedicated delivery App")
    if not os.environ.get("GH_TOKEN", "").startswith("ghs_"):
        raise Refusal("supply the dedicated installation token from the service credential store")
    os.umask(0o077)
    with (directory / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        verify_policy(app)
        from delivery_lane import initialize_journal, reconcile
        journal = directory / "publisher.sqlite3"
        creator = int(os.environ["PSYCHE_LANE_STATUS_CREATOR_ID"])
        store = directory / "lane.sqlite3"
        if args.action == "init":
            with store.open("xb"):
                pass
        with contextlib.closing(sqlite3.connect(store.as_uri() + "?mode=rw", uri=True)) as db:
            db.execute("PRAGMA synchronous=FULL")
            if args.action == "init":
                with db:
                    db.execute("CREATE TABLE lane(id INTEGER PRIMARY KEY CHECK(id=1), number INTEGER, head TEXT, base TEXT, tree TEXT)")
                    db.execute("INSERT INTO lane(id) VALUES(1)")
                initialize_journal(journal)
                return
            result = operate(db, args.action, holder, lambda h: reconcile(h, journal=journal, creator_id=creator))
            if result:
                print(result)


if __name__ == "__main__":
    main()
