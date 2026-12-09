"""Capture a local review snapshot from Psyche's canonical handoff and GitHub."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import subprocess

REPO = "OpenCoven/psyche"
URL = f"https://github.com/{REPO}"
LEDGER = f"{URL}/issues/9#issuecomment-7277857173"
ROOT = Path(__file__).resolve().parent.parent
QUALIFICATION_RECEIPT = re.compile(
    rf"\[Qualification receipt\]\((https://github\.com/{re.escape(REPO)}/(issues|pull)/(\d+)"
    r"#(issuecomment|pullrequestreview)-(\d+))\)"
)


def api(endpoint, *, pages=False):
    pagination = ["--paginate", "--slurp"] if pages else []
    return json.loads(subprocess.check_output(
        ["gh", "api", *pagination, f"repos/{REPO}/{endpoint}"],
        stderr=subprocess.DEVNULL, timeout=60 if pages else 25,
    ))


def api_items(endpoint, key=None):
    return [item for page in api(endpoint, pages=True) for item in (page[key] if key else page)]



def queue_items(endpoint):
    by_number = {}
    for item in api_items(endpoint):
        if by_number.setdefault(item["number"], item) != item:
            raise ValueError("queue changed during pagination")
    return by_number.values()


def ledger_rows(body):
    rows = {}
    for line in body.splitlines():
        cells = [cell.strip() for cell in line.strip("|").split("|")]
        if len(cells) == 4 and line.startswith("| #"):
            primary = re.match(r"#(\d+)\b", cells[0])
            if primary:
                row = tuple(cells)
                if rows.setdefault(int(primary.group(1)), row) != row:
                    raise ValueError("conflicting ledger rows")
    return rows


def latest_status_results(statuses):
    if statuses and all(status.get("created_at") for status in statuses):
        latest = max(status["created_at"] for status in statuses)
        statuses = [status for status in statuses if status["created_at"] == latest]
    return {status["state"] for status in statuses}


def candidate_state(pr, row, checks, statuses, required):
    if row is None:
        return "Unknown · no matching ledger row"
    pinned = re.match(rf"#{pr['number']} at `([a-f0-9]{{40}})`", row[0])
    if pinned is None:
        return "Unknown · ledger head is unspecified"
    head = pr["head"]["sha"]
    if head != pinned.group(1):
        return "Awaiting qualification · ledger is for a different head"
    exact_checks = [check for check in checks if check.get("head_sha") == head]
    pending = not required
    for rule in required:
        context, integration = rule["context"], rule.get("integration_id")
        eligible = [
            check for check in exact_checks
            if integration is None or (check.get("app") or {}).get("id") == integration
        ]
        slugs = {(check.get("app") or {}).get("slug") for check in eligible}
        actors = {f"{slug}[bot]" for slug in slugs if slug}
        check_results = {
            check["conclusion"] if check["status"] == "completed" else "pending"
            for check in eligible if check["name"] == context
        }
        status_results = latest_status_results([
            status for status in statuses if status["context"] == context
            and (integration is None or (status.get("creator") or {}).get("login") in actors)
        ])
        results = check_results | status_results
        if len(results) > 1:
            return "Unknown · conflicting required results"
        pending = pending or results != {"success"}
    return "Awaiting required checks" if pending else "Required checks passed on this head"


def positive_receipt_body(receipt):
    return (receipt.get("body") or "").partition("\n")[0].rstrip("\r") == "Qualification: passed"


def receipt_matches(pr, row):
    links = list(QUALIFICATION_RECEIPT.finditer(row[2]))
    if len(links) != 1:
        return False
    url, thread, number, kind, receipt_id = links[0].groups()
    head = pr["head"]["sha"]
    if thread == "pull" and int(number) != pr["number"]:
        return False
    if kind == "pullrequestreview":
        if thread != "pull":
            return False
        review = api(f"pulls/{number}/reviews/{receipt_id}")
        positive = review["state"] == "APPROVED" or (review["state"] == "COMMENTED" and positive_receipt_body(review))
        return review["html_url"] == url and review["commit_id"] == head and positive
    comment = api(f"issues/comments/{receipt_id}")
    return comment["html_url"] == url and positive_receipt_body(comment) and bool(re.search(rf"\b{head}\b", comment["body"]))


def scrub(cell):
    # Only the curated accountability table is rendered, with no provider HTML.
    return cell.replace("<", "&lt;").replace(">", "&gt;").replace("\n", " ")


def doc_at(main, path, draft_docs):
    if draft_docs:
        return (ROOT / path).read_text(encoding="utf-8")
    return subprocess.check_output(
        ["git", "-C", ROOT, "show", f"{main}:{path}"], text=True, stderr=subprocess.DEVNULL
    )


def milestone_table(roadmap):
    match = re.search(r"^## Progress site milestones\n(.*?)(?=^## |\Z)", roadmap, re.M | re.S)
    if match is None:
        return []
    return [line for line in match.group(1).splitlines() if line.startswith(("| ", "|---"))]


def snapshot(*, draft_docs=False):
    observed = datetime.now(timezone.utc).isoformat(timespec="seconds")
    try:
        main = api("git/ref/heads/main")["object"]["sha"]
    except (OSError, ValueError, subprocess.SubprocessError, KeyError):
        return "\n\n".join((
            "# Delivery progress", f"Unknown · main could not be verified at {observed}.",
            "## Shipped", "Unknown", "## Candidate checks and qualification", "Unknown",
            "## Blocked and next actions", f"Unknown · consult the [live ledger]({LEDGER}).",
            "## Roadmap milestones", "Unknown",
        )) + "\n"
    out = ["# Delivery progress", "",
           f"Main observed at [{main[:12]}]({URL}/commit/{main}) on {observed}. [Live delivery ledger]({LEDGER})", ""]
    if draft_docs:
        out += ["This local preview uses draft STATE.md and roadmap text. Squash claims are checked against observed main.", ""]
    out += ["## Shipped", ""]
    try:
        state = doc_at(main, "STATE.md", draft_docs)
    except (OSError, subprocess.SubprocessError):
        out += ["Unknown · the observed main handoff is unavailable locally. Fetch main and regenerate.", ""]
    else:
        for paragraph in state.split("\n\n"):
            sha = re.search(r"`([a-f0-9]{40})`", paragraph)
            number = re.search(r"^PR #(\d+)|\bthrough #(\d+)", paragraph)
            if sha is None or number is None or "\n" in paragraph:
                continue
            pr_number = number.group(1) or number.group(2)
            try:
                shipped = api(f"pulls/{pr_number}")
            except (OSError, ValueError, subprocess.SubprocessError, KeyError):
                out += [f"Unknown · #{pr_number} delivery could not be refreshed.", ""]
                continue
            if shipped["merged"] and shipped["merge_commit_sha"] == sha.group(1) and subprocess.run(
                ["git", "-C", ROOT, "merge-base", "--is-ancestor", sha.group(1), main],
                stderr=subprocess.DEVNULL, check=False,
            ).returncode == 0:
                out += [scrub(paragraph), ""]
        out += [f"[Verified handoff]({URL}/blob/{main}/STATE.md)", ""]
    out += ["## Candidate checks and qualification", ""]
    try:
        ledger = api("issues/comments/7277857173")["body"]
        rows = ledger_rows(ledger)
        ledger_main = re.search(r"^Main is `([a-f0-9]{40})`", ledger, re.MULTILINE)
        if ledger_main is None or ledger_main.group(1) != main:
            out += [f"Stale · the [ledger]({LEDGER}) has not caught up with observed main.", ""]
            raise ValueError("ledger is stale")
        if not rows:
            raise ValueError("empty ledger")
        issues = queue_items("issues?state=open&per_page=100")
        prs = queue_items("pulls?state=open&per_page=100")
        rules = api_items("rules/branches/main?per_page=100")
        required = [c for rule in rules if rule["type"] == "required_status_checks"
                    for c in rule["parameters"]["required_status_checks"]]
        if not required:
            raise ValueError("required checks unavailable")
    except (OSError, ValueError, subprocess.SubprocessError, KeyError, TypeError):
        out += ["Unknown · live queue evidence is unavailable.", "", "## Blocked and next actions", "",
                f"Unknown · check the last recorded owners in the [live ledger]({LEDGER})."]
    else:
        if not prs:
            out += ["No open pull requests."]
        for pr in prs:
            number = pr["number"]
            sha = pr["head"]["sha"]
            row = rows.get(number)
            try:
                checks = api_items(f"commits/{sha}/check-runs?filter=latest&per_page=100", "check_runs")
                statuses = api_items(f"commits/{sha}/statuses?per_page=100")
                state = candidate_state(pr, row, checks, statuses, required)
            except (OSError, ValueError, subprocess.SubprocessError, KeyError, TypeError):
                state = "Unknown · GitHub check results unavailable"
            base = pr["base"]
            base_current = base["ref"] == "main" and base["sha"] == main
            base_note = "" if base_current else " Base differs from the observed main."
            qualification = ""
            if state == "Required checks passed on this head":
                qualification = " Delivery qualification pending."
                try:
                    if base_current and receipt_matches(pr, row):
                        qualification = " Qualification recorded in #9."
                except (OSError, ValueError, subprocess.SubprocessError, KeyError, TypeError):
                    qualification = " Unknown · qualification receipt unavailable."
            draft = "Draft" if pr["draft"] else "Ready for review"
            title = re.sub(r"([\\`*_\[\]])", r"\\\1", scrub(pr["title"]))
            next_action = f" {scrub(row[1])}. {scrub(row[2])} {scrub(row[3])}" if row else ""
            out += [
                f"- [#{number}]({pr['html_url']}) · {title} · "
                f"[`{sha[:12]}`]({URL}/commit/{sha}) on `{base['sha'][:12]}` · {draft} · {state}."
                f"{base_note}{qualification} [Check results]({pr['html_url']}/checks).{next_action}"
            ]
        out += ["", "## Blocked and next actions", ""]
        open_issues = [item for item in issues if "pull_request" not in item]
        if not open_issues:
            out += ["No open issues."]
        for item in open_issues:
            number = item["number"]
            row = rows.get(number)
            details = f"{scrub(row[1])}. {scrub(row[2])} {scrub(row[3])}" if row else "Unknown. See the owning thread."
            out.append(f"- [#{number}]({item['html_url']}) · {details}")
    out += ["", "## Roadmap milestones", ""]
    try:
        milestones = milestone_table(doc_at(main, "docs/ROADMAP.md", draft_docs))
    except (OSError, subprocess.SubprocessError):
        milestones = []
    out += milestones or ["Unknown · the milestone table is unavailable."]
    out += ["", f"[Roadmap and milestone acceptance]({URL}/blob/{main}/docs/ROADMAP.md#progress-site-milestones)", ""]
    return "\n".join(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--draft-docs", action="store_true", help="Use local STATE.md and roadmap text for the preview")
    args = parser.parse_args()
    args.output.write_text(snapshot(draft_docs=args.draft_docs), encoding="utf-8")
