"""Psyche checkout capacity and owner-released retirement."""

import argparse
from contextlib import contextmanager
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import uuid
from urllib.parse import quote

LIMITS = {"linked worktrees": 15, "local branches": 32, "origin branches": 48, "stray remote refs": 0}
MAIN = "refs/heads/main"
TRACKING_MAIN = "refs/remotes/origin/main"
ENV = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
ENV["GIT_OPTIONAL_LOCKS"] = "0"


class Refusal(Exception):
    pass


def run(program, *args, cwd=None, allowed=(0,), data=None):
    result = subprocess.run(
        [program, *args], cwd=cwd, env=ENV, input=data, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    if result.returncode not in allowed:
        raise Refusal(f"{program} {args[0]} failed (exit {result.returncode}).")
    return result


def git(*args, cwd=None):
    return os.fsdecode(run("git", *args, cwd=cwd).stdout).rstrip("\n")


def ancestor(tip, base):
    return run("git", "merge-base", "--is-ancestor", tip, base, allowed=(0, 1)).returncode == 0


def refs(namespace):
    return dict(row.split("\t", 1) for row in git(
        "for-each-ref", "--format=%(refname)%09%(objectname)", namespace
    ).splitlines())


def worktrees():
    records = git("worktree", "list", "--porcelain", "-z").split("\0\0")
    return [dict(field.partition(" ")[::2] for field in record.split("\0") if field)
            for record in records if record.startswith("worktree ")]


def inventory(live=None):
    trees = worktrees()
    local = refs("refs/heads")
    tracking = refs("refs/remotes")
    remote_urls = run("git", "config", "--null", "--get-regexp", r"^remote\..+\.url$", allowed=(0, 1))
    configured = set()
    for entry in os.fsdecode(remote_urls.stdout).split("\0"):
        key, _, value = entry.partition("\n")
        if value:
            configured.add(key[len("remote."):-len(".url")])
    stray = [ref for ref in tracking if ref.split("/")[2] not in configured | {"origin"}]
    origin = live.heads if live else {
        ref: tip for ref, tip in tracking.items()
        if ref.startswith("refs/remotes/origin/") and ref != "refs/remotes/origin/HEAD"
    }
    counts = {
        "linked worktrees": len(trees) - 1,
        "local branches": len(local.keys() - {MAIN}),
        "origin branches": len(origin.keys() - {MAIN, TRACKING_MAIN}),
        "stray remote refs": len(stray),
    }
    return {
        "counts": counts,
        "limits": LIMITS,
        "worktrees": trees,
        "local_branches": local,
        "origin_branches": origin,
        "stray_remote_refs": stray,
        "origin_source": "live" if live else "cached",
    }


def pressure(data, **increments):
    counts = data["counts"]
    return [f"{name}: {counts[name] + increments.get(name, 0)}/{limit}"
            for name, limit in LIMITS.items() if counts[name] + increments.get(name, 0) > limit]


def branch_ref(branch):
    # Don't pass branch syntax such as @{-1} or a leading option on to Git.
    if branch.startswith("-") or branch == "HEAD":
        raise Refusal("Supply a literal topic branch name.")
    ref = f"refs/heads/{branch}"
    git("check-ref-format", ref)
    if ref == MAIN:
        raise Refusal("main is protected.")
    return ref


@contextmanager
def lock(issue):
    common = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir"))
    path = common / "psyche-worktree.lock"
    try:
        path.mkdir()
    except FileExistsError:
        raise Refusal("Hygiene lock is held. Check its owner.json before recovering it.") from None
    owner = path / "owner.json"
    try:
        owner.write_text(json.dumps({"pid": os.getpid(), "issue": issue}) + "\n", encoding="utf-8")
        yield
    finally:
        owner.unlink(missing_ok=True)
        path.rmdir()


def capacity(data, **increments):
    over = pressure(data, **increments)
    if over:
        raise Refusal("Capacity exceeded (" + ", ".join(over) + "). Run inventory and retire released work.")


@dataclass
class Origin:
    url: str
    repo: str
    heads: dict

    @classmethod
    def read(cls):
        fetch = git("remote", "get-url", "--all", "origin").splitlines()
        push = git("remote", "get-url", "--push", "--all", "origin").splitlines()
        if len(fetch) != 1 or push != fetch:
            raise Refusal("Lifecycle operations require one matching origin fetch and push URL.")
        match = re.fullmatch(
            r"(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)"
            r"([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)", fetch[0]
        )
        if not match:
            raise Refusal("Live lifecycle operations require a GitHub origin on github.com.")
        repo = match[1].removesuffix(".git")
        heads = dict(line.split("\t")[::-1] for line in git("ls-remote", "--heads", fetch[0]).splitlines())
        if MAIN not in heads:
            raise Refusal("Live origin does not have main.")
        return cls(fetch[0], repo, heads)

    def api(self, path, paginate=False):
        flags = ("--paginate", "--slurp") if paginate else ()
        data = json.loads(run("gh", "api", "--hostname", "github.com",
                              f"repos/{self.repo}/{path}", *flags).stdout)
        return [item for page in data for item in page] if paginate else data

    def relationships(self):
        opened = self.api("pulls?state=open&per_page=100", paginate=True)
        closed = self.api("pulls?state=closed&per_page=100", paginate=True)
        return relationships(self.repo, opened, closed)

    def base(self):
        base = self.heads[MAIN]
        if git("rev-parse", "--verify", TRACKING_MAIN) != base:
            raise Refusal("Local origin/main differs from live main. Fetch origin and rerun.")
        return base


def relationships(repo, opened, closed):
    def belongs(side):
        return (side.get("repo") or {}).get("full_name", "").casefold() == repo.casefold()

    active = {f"refs/heads/{pr[side]['ref']}" for pr in opened for side in ("head", "base")
              if belongs(pr[side])}
    merged = {}
    for pr in closed:
        head = pr["head"]
        if pr["merged_at"] and pr["merge_commit_sha"] and belongs(head) and belongs(pr["base"]):
            key = f"refs/heads/{head['ref']}", head["sha"]
            merged.setdefault(key, []).append((pr["number"], pr["merge_commit_sha"]))
    return active, merged


def merged_delivery(ref, tip, base, merged):
    for number, commit in merged.get((ref, tip), ()):
        # A PR may target another branch. Its integration must have reached main.
        present = run("git", "cat-file", "-e", f"{commit}^{{commit}}", allowed=(0, 1, 128))
        if present.returncode == 0 and ancestor(commit, base):
            return {"merged_pr": number, "integration": commit, "ancestor_of": base}
    return None


def create(args):
    ref = branch_ref(args.branch)
    with lock(args.issue):
        if os.path.lexists(args.path) or ref in refs("refs/heads"):
            raise Refusal("Destination or branch already exists.")
        live = Origin.read() if "origin" in git("remote").splitlines() else None
        data = inventory(live)
        capacity(data, **{"linked worktrees": 1, "local branches": 1})
        source = live.base() if live else git("rev-parse", "--verify", TRACKING_MAIN)
        if live and ref in live.heads:
            raise Refusal("Branch name already exists on origin.")
        git("worktree", "add", "--no-track", "-b", args.branch, str(Path(args.path).absolute()), source)
        print(f"Allocated {args.path} at {source} for issue #{args.issue}.")


def push(url, ref, expected, source):
    git("push", f"--force-with-lease={ref}:{expected}", url, f"{source}:{ref}")


def record_capacity_exception(origin, issue, reason, ref, head, count):
    ticket = origin.api(f"issues/{issue}")
    if ticket["state"] != "open" or "pull_request" in ticket:
        raise Refusal("The capacity exception requires an open owning issue.")
    reason = " ".join(reason.split())
    if not reason:
        raise Refusal("Supply a reason for the capacity exception.")
    body = (f"One publication requested for `{ref}` at `{head}`. Origin has {count} topic "
            f"branches and this push would bring it to {count + 1} against a limit of "
            f"{LIMITS['origin branches']}. {reason}")
    preview = run("gh", "api", "--hostname", "github.com", "markdown", "--input", "-",
                  data=json.dumps({"text": body, "mode": "gfm", "context": origin.repo}).encode()).stdout.strip()
    if b"<br" in preview or b"\n" in preview or not preview.startswith(b"<p") or not preview.endswith(b"</p>"):
        raise Refusal("The exception comment must render as one prose paragraph.")
    posted = json.loads(run(
        "gh", "api", "--hostname", "github.com", f"repos/{origin.repo}/issues/{issue}/comments",
        "--input", "-", data=json.dumps({"body": body}).encode()
    ).stdout)
    if posted["body"] != body:
        raise Refusal("GitHub did not return the recorded capacity exception.")
    print(f"Recorded capacity exception: {posted['html_url']}", flush=True)


def publish(args):
    branch = git("symbolic-ref", "HEAD").removeprefix("refs/heads/")
    ref = branch_ref(branch)
    with lock(args.issue):
        origin = Origin.read()
        head = git("rev-parse", "HEAD")
        old = origin.heads.get(ref, "")
        if old:
            if not ancestor(old, head):
                raise Refusal("Publication must be a fast-forward. Fetch the current branch first.")
        else:
            count = len(origin.heads.keys() - {MAIN})
            if count >= LIMITS["origin branches"]:
                if not args.capacity_reason:
                    raise Refusal("Origin branch capacity exceeded. Retire a released branch or record an exception.")
                record_capacity_exception(origin, args.issue, args.capacity_reason, ref, head, count)
        push(origin.url, ref, old, head)
        print(f"Published {ref} at {head}.")


def same_or_nested(path, root):
    return path == root or root in path.parents


def removable_worktree(selected, trees, expected):
    path = selected.resolve()
    known = [Path(row["worktree"]).resolve() for row in trees]
    if path in (known[0], Path(git("rev-parse", "--show-toplevel")).resolve()):
        raise Refusal("The primary or current worktree cannot be retired.")
    if any(other != path and same_or_nested(other, path) for other in known):
        raise Refusal("The worktree contains another registered checkout.")
    row = next((entry for entry in trees if Path(entry["worktree"]).resolve() == path), None)
    if not row or row.get("HEAD") != expected or Path(row["worktree"]).is_symlink():
        raise Refusal("Worktree registration, path or tip changed.")
    if "locked" in row or "prunable" in row or not path.is_dir():
        raise Refusal("Worktree is locked, missing or unavailable.")
    if Path(git("rev-parse", "--show-toplevel", cwd=path)).resolve() != path or (
        git("rev-parse", "HEAD", cwd=path) != expected
    ):
        raise Refusal("Worktree HEAD changed.")
    for state in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply",
                  "sequencer", "BISECT_START"):
        git_path = git("rev-parse", "--git-path", state, cwd=path)
        if os.path.lexists(path / git_path):
            raise Refusal("Worktree has an in-progress Git operation.")
    if git("for-each-ref", "--format=%(refname)", "refs/worktree", "refs/bisect", "refs/rewritten",
           cwd=path):
        raise Refusal("Worktree has worktree-specific refs. Preserve and resolve them before retirement.")
    if any(entry[0].islower() or entry.startswith("S ") for entry in
           git("ls-files", "-v", "-z", cwd=path).split("\0") if entry):
        raise Refusal("Worktree has assume-unchanged or skip-worktree entries.")
    if any(entry.startswith("160000 ") for entry in git("ls-files", "--stage", "-z", cwd=path).split("\0")):
        raise Refusal("Worktree contains a submodule.")
    if git("status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored", cwd=path):
        raise Refusal("Worktree has staged, unstaged, untracked or ignored contents.")
    return row


def protect_reflog(ref, tip, base, cwd=None):
    history = git("reflog", "show", "--format=%H", ref, cwd=cwd).splitlines()
    for commit in set(history) - {tip, base}:
        if ancestor(commit, tip) or ancestor(commit, base):
            continue
        if not git("for-each-ref", f"--contains={commit}", "--format=%(refname)", "refs/heads", "refs/tags"):
            raise Refusal("A reflog contains unique history. Retain it on a named ref before retirement.")


def archive_tip(directory, trees, source, tip, record, cwd=None):
    root = directory.resolve()
    if any(same_or_nested(root, Path(row["worktree"]).resolve()) for row in trees):
        raise Refusal("Recovery archive must be outside every registered worktree.")
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    receipt = Path(tempfile.mkdtemp(prefix=f"{tip[:12]}-", dir=root))
    bundle = receipt / "tip.bundle"
    git("bundle", "create", str(bundle), source, cwd=cwd)
    with tempfile.TemporaryDirectory() as restored:
        git("init", "--quiet", "--bare", "--template=",
            f"--object-format={git('rev-parse', '--show-object-format')}", restored)
        git("fetch", "--quiet", "--no-tags", str(bundle), source, cwd=restored)
        if git("rev-parse", "FETCH_HEAD", cwd=restored) != tip:
            raise Refusal("Recovery bundle did not restore the expected tip.")
    manifest = receipt / "manifest.json"
    manifest.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(f"Verified recovery bundle: {bundle}", flush=True)


def require_oid(tip):
    digits = 40 if git("rev-parse", "--show-object-format") == "sha1" else 64
    if not re.fullmatch(rf"[a-f0-9]{{{digits}}}", tip):
        raise Refusal("Supply the full expected object ID.")


def stray_tip(ref, expected):
    if ref not in inventory()["stray_remote_refs"]:
        raise Refusal("Tracking ref is absent or belongs to a configured remote.")
    if run("git", "symbolic-ref", "--quiet", ref, allowed=(0, 1)).returncode == 0:
        raise Refusal("Symbolic tracking ref requires owner review and targeted no-deref removal.")
    if refs("refs/remotes").get(ref) != expected:
        raise Refusal("Tracking ref changed or is absent.")


def retire_tracking(args):
    require_oid(args.expect)
    with lock(args.release_issue):
        stray_tip(args.ref, args.expect)
        if not args.apply:
            print(json.dumps({"action": "preview", "ref": args.ref, "tip": args.expect}))
            return
        protect_reflog(args.ref, args.expect, args.expect)
        archive_tip(Path(args.archive), worktrees(), args.ref, args.expect, {
            "tip": args.expect, "bundle_ref": args.ref, "tracking_ref": args.ref,
            "release_issue": args.release_issue,
        })
        stray_tip(args.ref, args.expect)
        protect_reflog(args.ref, args.expect, args.expect)
        git("update-ref", "--no-deref", "-d", args.ref, args.expect)
        print(f"Retired {args.ref} at {args.expect}.")


def retirement(args):
    ref = branch_ref(args.branch) if args.branch else None
    if not ref and (not args.worktree or args.remote):
        raise Refusal("Specify a branch or a detached worktree.")
    if args.remote and args.worktree:
        raise Refusal("Retire an origin branch separately from its worktree.")
    if args.abandoned and args.remote:
        raise Refusal("Origin retirement requires exact delivery evidence.")
    require_oid(args.expect)
    with lock(args.release_issue):
        trees, origin, proof, row = retirement_state(args, ref)
        if not args.apply:
            print(json.dumps({"action": "preview", "tip": args.expect, "delivery": proof}))
            return
        # A temporary named ref is only needed when the exact origin tip is not
        # reachable under an appropriate local name.
        source = ref or "HEAD"
        cwd = args.worktree
        original_url = origin.url if origin else None
        if args.remote:
            cwd = None
            source = f"refs/psyche-recovery/{uuid.uuid4().hex}"
            git("fetch", "--quiet", "--no-tags", "--no-write-fetch-head", origin.url,
                f"{args.expect}:{source}")
        try:
            archive_tip(Path(args.archive), trees, source, args.expect, {
                "tip": args.expect, "bundle_ref": source, "branch": ref,
                "worktree": row["worktree"] if row else None, "remote": args.remote,
                "release_issue": args.release_issue, "delivery": proof,
            }, cwd)
        finally:
            if args.remote:
                git("update-ref", "--no-deref", "-d", source, args.expect)
        _, origin, _, row = retirement_state(args, ref)
        if (origin.url if origin else None) != original_url:
            raise Refusal("Origin changed during retirement. Recovery bundle retained.")
        if args.remote:
            push(origin.url, ref, args.expect, "")
        elif row:
            git("worktree", "remove", row["worktree"])
        if ref and not args.remote:
            if any(tree.get("branch") == ref for tree in worktrees()):
                raise Refusal("Branch is now checked out. Recovery bundle retained.")
            git("update-ref", "--no-deref", "-d", ref, args.expect)
        print(f"Retired {ref or row['worktree']} at {args.expect}.")


def retirement_state(args, ref):
    trees = worktrees()
    if args.worktree:
        row = removable_worktree(Path(args.worktree), trees, args.expect)
        if (row.get("branch") != ref or (ref is None and "detached" not in row)):
            raise Refusal("Worktree is not attached to the selected branch or detached as requested.")
    else:
        row = None
    if not args.remote and ref:
        if refs("refs/heads").get(ref) != args.expect:
            raise Refusal("Local branch tip changed or is absent.")
        if ref in git("for-each-ref", "--format=%(upstream)", "refs/heads").splitlines():
            raise Refusal("Another local branch tracks this branch.")
        selected = [tree for tree in trees if tree.get("branch") == ref]
        if selected != ([row] if row else []):
            raise Refusal("Branch is checked out. Supply the released worktree path.")
    origin = Origin.read() if "origin" in git("remote").splitlines() else None
    if args.remote and not origin:
        raise Refusal("Origin retirement requires live GitHub evidence.")
    if origin:
        active, merged = origin.relationships()
        if ref in active:
            raise Refusal("Branch is an open PR head or base.")
        # A detached checkout at an open PR's origin head still has a live owner.
        if not ref and args.expect in (origin.heads.get(name) for name in active):
            raise Refusal("Detached tip is referenced by an open PR.")
        base = origin.base()
        if args.remote:
            if origin.heads.get(ref) != args.expect:
                raise Refusal("Origin branch changed or is absent.")
            metadata = origin.api("branches/" + quote(args.branch, safe=""))
            if metadata["protected"] or metadata["commit"]["sha"] != args.expect:
                raise Refusal("Origin branch is protected or changed.")
            if (ref, args.expect) not in merged:
                raise Refusal("Origin retirement requires an exact merged PR for this branch and tip.")
    else:
        merged = {}
        base = git("rev-parse", "--verify", TRACKING_MAIN)
    if not args.remote and ancestor(args.expect, base):
        proof = {"ancestor_of": base}
    else:
        proof = merged_delivery(ref, args.expect, base, merged)
    if not proof and args.abandoned:
        proof = {"owner_abandoned": True}
    if not proof:
        raise Refusal("No delivery proof for this exact tip. Retain it for owner review.")
    if ref and not args.remote:
        protect_reflog(ref, args.expect, base)
    if row:
        protect_reflog("HEAD", args.expect, base, row["worktree"])
    return trees, origin, proof, row


def report(args):
    live = Origin.read() if args.live else None
    data = inventory(live)
    issues = pressure(data)
    if live and args.action == "inventory":
        base = live.base()
        active, merged = live.relationships()
        data["open_pr_refs"] = sorted(active)
        data["delivery_candidates"] = {
            ref: proof for ref, tip in live.heads.items()
            if ref != MAIN and ref not in active
            for proof in [merged_delivery(ref, tip, base, merged)] if proof
        }
    if args.action == "inventory":
        cutoff = int(time.time()) - 30 * 86400
        timestamps = {}
        for line in git(
            "for-each-ref", "--format=%(objectname) %(committerdate:unix)", "refs/heads", "refs/remotes"
        ).splitlines():
            oid, date = line.split(" ", 1)
            if date:
                timestamps[oid] = int(date)
        data["inactive_tips"] = {
            ref: tip for ref, tip in (data["local_branches"] | data["origin_branches"]).items()
            if ref not in (MAIN, TRACKING_MAIN) and tip in timestamps and timestamps[tip] < cutoff
        }
    if args.json:
        print(json.dumps(data, indent=2, sort_keys=True))
    elif args.action != "observe" or issues:
        print(f"Worktree capacity (origin counts {data['origin_source']}): " +
              ", ".join(f"{name} {count}/{LIMITS[name]}" for name, count in data["counts"].items()),
              flush=True)
        for ref, proof in sorted(data.get("delivery_candidates", {}).items()):
            print(f"  Review {ref} at {data['origin_branches'][ref]} (merged PR #{proof['merged_pr']}).")
        if data.get("inactive_tips"):
            print(f"  {len(data['inactive_tips'])} refs have locally known commit dates older than 30 days. Review their owners.")
        if issues and args.action != "inventory":
            print("Run python3 scripts/task-worktree.py inventory --live for retirement evidence.", flush=True)
    if args.action == "check":
        capacity(data)


def issue_number(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("Supply a positive GitHub issue number.")
    return number


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    for name in ("inventory", "check", "observe"):
        command = actions.add_parser(name)
        command.add_argument("--live", action="store_true")
        command.add_argument("--json", action="store_true")
        command.set_defaults(handler=report)
    command = actions.add_parser("create")
    command.add_argument("--issue", required=True, type=issue_number)
    command.add_argument("--branch", required=True)
    command.add_argument("--path", required=True)
    command.set_defaults(handler=create)
    command = actions.add_parser("publish")
    command.add_argument("--issue", required=True, type=issue_number)
    command.add_argument("--capacity-reason", help="Record one over-capacity publication on the owning issue.")
    command.set_defaults(handler=publish)
    command = actions.add_parser("retire")
    command.add_argument("--branch")
    command.add_argument("--worktree")
    command.add_argument("--remote", action="store_true")
    command.add_argument("--abandoned", action="store_true")
    command.set_defaults(handler=retirement)
    tracking = actions.add_parser("retire-tracking")
    tracking.add_argument("--ref", required=True)
    tracking.set_defaults(handler=retire_tracking)
    for entry in (command, tracking):
        entry.add_argument("--expect", required=True)
        entry.add_argument("--archive", required=True)
        entry.add_argument("--release-issue", required=True, type=issue_number)
        entry.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    try:
        args.handler(args)
    except (Refusal, OSError, ValueError, KeyError) as error:
        parser.exit(1, f"Repository hygiene: {error}\n")


if __name__ == "__main__":
    main()
