"""Synchronous status publisher for the sole trusted delivery controller.

The caller holds its deployment-wide lock through reconciliation and merge.
The journal and dedicated GitHub App identity belong exclusively to that controller.
"""

from collections import Counter
from contextlib import closing
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import uuid

REPO = "OpenCoven/psyche"
BASE_REF = "main"
LABEL = "g2-delivery-lane"
CONTEXT = "Delivery lane"
SHA = re.compile(r"[0-9a-f]{40}")


class LaneError(Exception):
    pass


def _api(*args):
    result = subprocess.run(["gh", "api", "--hostname", "github.com", *args], check=True, capture_output=True, text=True, timeout=60)
    return json.loads(result.stdout)


def _pages(endpoint):
    pages = _api("--paginate", "--slurp", endpoint)
    if not isinstance(pages, list) or not pages or any(not isinstance(page, list) for page in pages):
        raise LaneError("incomplete paginated GitHub response")
    return [entry for page in pages for entry in page]


def open_pulls():
    # Include all base branches. A retargeted PR can share the successful SHA.
    return _pages(f"repos/{REPO}/pulls?state=open&per_page=100")


def inventory(raw):
    result = {}
    for pull in raw:
        number = pull["number"]
        base = pull["base"]
        head = pull["head"]
        sha = head["sha"]
        if (type(number) is not int or number <= 0 or number in result or pull["state"] != "open"
                or base["repo"]["full_name"] != REPO or not base["ref"]
                or not isinstance(sha, str) or not SHA.fullmatch(sha) or not isinstance(pull["labels"], list)):
            raise LaneError("invalid or ambiguous open pull inventory")
        labels = {label["name"] for label in pull["labels"]}
        same_repo = head["repo"] is not None and head["repo"]["full_name"] == REPO
        result[number] = (sha, base["ref"], same_repo, LABEL in labels)
    return result


def eligible(pulls, holder):
    if holder is None:
        return False
    number, sha = holder
    labelled = [n for n, (_, base, _, label) in pulls.items() if base == BASE_REF and label]
    counts = Counter(row[0] for row in pulls.values())
    return labelled == [number] and pulls[number] == (sha, BASE_REF, True, True) and counts[sha] == 1


def current_status(sha, creator_id):
    statuses = _pages(f"repos/{REPO}/commits/{sha}/statuses?per_page=100")
    for status in statuses:  # GitHub returns newest first.
        if status["context"] == CONTEXT and status["creator"]["id"] == creator_id:
            return status
    return None


def post_status(sha, state, marker):
    return _api("--method", "POST", f"repos/{REPO}/statuses/{sha}", "-f", f"context={CONTEXT}",
                "-f", f"state={state}", "-f", f"description={marker}")


def initialize_journal(journal):
    """Provision once while deliveries are paused and previous statuses are audited."""
    journal = Path(journal)
    with journal.open("xb"):
        pass
    with closing(sqlite3.connect(journal)) as db, db:
        db.executescript("""
            CREATE TABLE identity(id INTEGER PRIMARY KEY CHECK(id=1), creator INTEGER NOT NULL);
            CREATE TABLE grants(sha TEXT PRIMARY KEY NOT NULL);
            CREATE TABLE pending(id INTEGER PRIMARY KEY CHECK(id=1), sha TEXT NOT NULL,
                                 state TEXT NOT NULL, marker TEXT NOT NULL);
        """)
    # Persist the directory entry before the first status can be issued.
    if os.name == "posix":
        fd = os.open(journal.parent, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def _finish(db, creator_id):
    pending = db.execute("SELECT sha, state, marker FROM pending").fetchone()
    if not pending:
        return
    sha, state, marker = pending
    observed = current_status(sha, creator_id)
    if not observed or observed["state"] != state or observed["description"] != marker:
        raise LaneError("unconfirmed status operation; quiesce the writer and reconcile before transfer")
    with db:
        if state == "success":
            db.execute("INSERT OR IGNORE INTO grants VALUES (?)", (sha,))
        else:
            db.execute("DELETE FROM grants WHERE sha=?", (sha,))
        db.execute("DELETE FROM pending")


def _write(db, sha, state, reason, creator_id):
    marker = f"{reason} [{uuid.uuid4().hex}]"
    with db:
        db.execute("INSERT INTO pending VALUES (1, ?, ?, ?)", (sha, state, marker))
    post_status(sha, state, marker)
    _finish(db, creator_id)


def _block(db, sha, reason, creator_id):
    observed = current_status(sha, creator_id)
    if observed and observed["state"] == "failure" and observed["description"].startswith(reason + " ["):
        with db:
            db.execute("DELETE FROM grants WHERE sha=?", (sha,))
    else:
        _write(db, sha, "failure", reason, creator_id)


def reconcile(holder, *, journal, creator_id):
    """Return the verified (PR, SHA) or None for revoke-all. Refusals raise LaneError."""
    if type(creator_id) is not int or creator_id <= 0:
        raise LaneError("dedicated status creator ID is required")
    if holder is not None and (not isinstance(holder, tuple) or len(holder) != 2 or type(holder[0]) is not int
                               or not 0 < holder[0] <= 2**63 - 1
                               or not isinstance(holder[1], str) or not SHA.fullmatch(holder[1])):
        raise LaneError("invalid controller authority")
    try:
        with closing(sqlite3.connect(Path(journal).resolve().as_uri() + "?mode=rw", uri=True)) as db:
            db.execute("PRAGMA synchronous=FULL")
            with db:
                db.execute("INSERT OR IGNORE INTO identity VALUES (1, ?)", (creator_id,))
                if db.execute("SELECT creator FROM identity").fetchone() != (creator_id,):
                    raise LaneError("journal belongs to a different status creator")
            reason = f"Lane reserved for #{holder[0]}; wait for its release" if holder else "No authorized delivery lane holder"
            _finish(db, creator_id)
            # Revoke even when a PR closed, rebased, retargeted, or inventory now fails.
            for (sha,) in db.execute("SELECT sha FROM grants ORDER BY sha").fetchall():
                _block(db, sha, reason, creator_id)
            pulls = inventory(open_pulls())
            labelled = [n for n, (_, base, _, label) in pulls.items() if base == BASE_REF and label]
            if len(labelled) > 1:
                reason = "Lane contested; keep one delivery lane label"
            elif not labelled or holder is None:
                reason = "No authorized delivery lane holder"
            elif not eligible(pulls, holder):
                reason = "Label, unique head and authorized delivery holder must agree"
            for sha in sorted({sha for sha, base, _, _ in pulls.values() if base == BASE_REF}):
                _block(db, sha, reason, creator_id)
            if holder is None:
                return None
            if not eligible(pulls, holder) or inventory(open_pulls()) != pulls:
                raise LaneError("exact holder, label, unique SHA and stable inventory are required")
            _write(db, holder[1], "success", f"Delivery lane held by #{holder[0]}", creator_id)
            confirmed = False
            try:
                confirmed = inventory(open_pulls()) == pulls
                if not confirmed:
                    raise LaneError("pull inventory changed during grant")
                return holder
            finally:
                if not confirmed:
                    # Record revocation intent before contacting GitHub again. A failed
                    # read or uncertain revoke must block every subsequent transfer.
                    _write(db, holder[1], "failure", "Unverified inventory; reacquire the delivery lane", creator_id)
    except (KeyError, TypeError, ValueError, sqlite3.Error, OSError, subprocess.SubprocessError) as exc:
        raise LaneError("unverified controller status or inventory") from exc
