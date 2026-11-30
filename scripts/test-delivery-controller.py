"""Exercise persisted controller transitions with an in-memory GitHub substitute."""
from contextlib import closing
import json
import os
import sys
import subprocess
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import delivery_controller as c

A = (1, "a" * 40)
B = (2, "b" * 40)
BASE = "c" * 40
TREE = "d" * 40
DELIVERED = "e" * 40


class ControllerTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "lane"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("CREATE TABLE lane(id INTEGER PRIMARY KEY, number, head, base, tree)")
            db.execute("INSERT INTO lane(id) VALUES(1)")
        self.grant = None
        self.writes = 0
        self.merged = False

    def publish(self, holder):
        self.grant = holder
        return holder

    def run_action(self, action, holder=None):
        # Reopen the on-disk state between invocations, including after failure.
        db = sqlite3.connect(self.path)
        try:
            return c.operate(db, action, holder, self.publish, read_proposal=lambda *_: (BASE, TREE),
                             request=self.request)
        finally:
            db.close()

    def request(self, path, *args):
        if path.endswith("/merge"):
            self.writes += 1
            self.assertIn("sha=" + self.grant[1], args)
            raise TimeoutError("unknown merge outcome")
        if path.startswith("pulls/"):
            return {"merged": self.merged, "head": {"sha": self.grant[1]}, "merge_commit_sha": DELIVERED}
        if path.startswith("git/commits/"):
            return {"sha": DELIVERED, "parents": [{"sha": BASE}], "tree": {"sha": TREE}}
        self.fail(path)

    def test_transfer_both_directions_then_release(self):
        for old, new in ((A, B), (B, A)):
            self.run_action("transfer", old)
            self.run_action("transfer", new)
            with self.assertRaises(c.Refusal):
                self.run_action("merge", old)
            self.assertEqual(self.grant, new)
        self.run_action("release")
        with self.assertRaises(c.Refusal):
            self.run_action("merge", A)
        self.assertEqual(self.writes, 0)

    def test_failed_transfer_cannot_be_completed_by_a_later_merge(self):
        self.run_action("transfer", A)
        with patch.object(self, "publish", side_effect=[None, TimeoutError()]), self.assertRaises(TimeoutError):
            self.run_action("transfer", B)
        for prior in (A, B):
            with self.assertRaises(c.Refusal):
                self.run_action("merge", prior)
        self.assertEqual(self.writes, 0)
        self.run_action("transfer", B)
        self.assertEqual(self.grant, B)

    def test_unknown_merge_freezes_transfers_and_restarts_without_resubmission(self):
        self.run_action("transfer", A)
        with self.assertRaises(TimeoutError):
            self.run_action("merge", A)
        for action, holder in (("transfer", B), ("release", None), ("merge", A), ("recover", None)):
            with self.assertRaises(c.Refusal):
                self.run_action(action, holder)
        self.merged = True
        with patch.object(c, "verify_push", side_effect=c.Refusal("push pending")):
            with self.assertRaises(c.Refusal):
                self.run_action("recover")
        self.assertEqual(self.grant, A)
        with patch.object(c, "verify_push") as push:
            self.assertEqual(self.run_action("recover"), DELIVERED)
            push.assert_called_once()
        self.assertIsNone(self.grant)
        self.assertEqual(self.writes, 1)

    def test_definitive_refusal_is_recorded_and_allows_transfer_after_restart(self):
        self.run_action("transfer", A)
        with patch.object(self, "request", side_effect=c.MergeRejected("HTTP 409")), self.assertRaises(c.MergeRejected):
            self.run_action("merge", A)
        with closing(sqlite3.connect(self.path)) as db:
            self.assertEqual(db.execute("SELECT * FROM merge_refusals").fetchall(), [(*A, BASE, TREE, "HTTP 409")])
        self.run_action("transfer", B)
        self.assertEqual(self.grant, B)

    def test_merge_response_classification(self):
        cases = [(405, 1, {"message": "refused"}, c.MergeRejected),
                 (409, 1, {"message": "changed"}, c.MergeRejected),
                 (200, 0, {"merged": False}, c.MergeRejected),
                 (502, 1, {"message": "gateway failure"}, c.Refusal),
                 (202, 0, {"merged": False}, c.Refusal)]
        for code, rc, body, expected in cases:
            output = f"HTTP/2.0 {code} result\nX-GitHub-Request-Id: demo\n\n{json.dumps(body)}"
            with self.subTest(code=code), patch.object(c.subprocess, "run", return_value=subprocess.CompletedProcess([], rc, output)), self.assertRaises(expected) as cm:
                c.api("pulls/1/merge", "--method", "PUT")
            self.assertIs(type(cm.exception), expected)

    def test_wrong_tree_keeps_merge_pending(self):
        self.run_action("transfer", B)
        with self.assertRaises(TimeoutError):
            self.run_action("merge", B)
        self.merged = True
        with patch(__name__ + ".TREE", BASE), self.assertRaises(c.Refusal):
            self.run_action("recover")
        self.assertEqual(self.grant, B)

    def test_ambiguous_grant_never_submits_a_merge(self):
        self.run_action("transfer", A)
        with patch.object(self, "publish", side_effect=TimeoutError), self.assertRaises(TimeoutError):
            self.run_action("merge", A)
        self.assertEqual(self.writes, 0)


@unittest.skipUnless(os.name == "posix", "the provisioned controller host uses POSIX locks")
class ProcessLockTests(unittest.TestCase):
    def test_entrypoint_holds_lock_through_reconciliation(self):
        # A second process attempts the same OS lock while the real entrypoint is
        # inside operate(), then after it returns.
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            def competing_process():
                code = ("import fcntl,sys; f=open(sys.argv[1]); "
                        "fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)")
                return subprocess.run([sys.executable, "-c", code, str(directory / "lock")],
                                      capture_output=True, text=True)

            def observe(*args):
                attempt = competing_process()
                self.assertNotEqual(attempt.returncode, 0)
                self.assertIn("BlockingIOError", attempt.stderr)

            with closing(sqlite3.connect(directory / "lane.sqlite3")):
                pass
            env = {"PSYCHE_DELIVERY_DIRECTORY": tmp, "PSYCHE_DELIVERY_APP_ID": "42",
                   "PSYCHE_LANE_STATUS_CREATOR_ID": "17", "GH_TOKEN": "ghs_local_fixture"}
            with patch.dict(os.environ, env), patch.object(sys, "argv", ["controller", "release"]), \
                    patch.object(c, "verify_policy"), patch.object(c, "operate", side_effect=observe):
                original = os.umask(0o077)
                try:
                    c.main()
                finally:
                    os.umask(original)
            self.assertEqual(competing_process().returncode, 0)


class PushTests(unittest.TestCase):
    def setUp(self):
        def job(name):
            return {"name": name, "conclusion": "success", "steps": [
                {"name": "G2 evidence relationships", "conclusion": "success"}]}
        self.jobs = {"contributor.yml": [], "ci.yml": []}
        for name in sorted(c.REQUIRED - {"Delivery readiness"}):
            key = "contributor.yml" if name.startswith("Contributor commands") else "ci.yml"
            self.jobs[key].append(job(name))

    def request(self, path):
        if path == "branches/main":
            return {"commit": {"sha": DELIVERED}}
        if path.startswith("actions/workflows/"):
            workflow = path.split("/")[2]
            return {"workflow_runs": [{"id": workflow, "run_attempt": 2, "head_sha": DELIVERED, "conclusion": "success"}]}
        if path.startswith("actions/runs/"):
            rows = self.jobs[path.split("/")[2]]
            self.assertIn("/attempts/2/jobs?", path)
            return {"total_count": len(rows), "jobs": rows}
        if path.startswith("commits/"):
            return [{"context": "Delivery readiness", "creator": {"login": "github-actions[bot]"}, "state": "success"}]
        self.fail(path)

    def test_expected_jobs_with_three_g2_steps(self):
        c.verify_push(DELIVERED, self.request)

    def test_green_aggregate_cannot_hide_missing_skipped_duplicate_or_unproved_jobs(self):
        for workflow, change in (("contributor.yml", "missing"), ("ci.yml", "duplicate"),
                                 ("contributor.yml", "skipped"), ("ci.yml", "g2")):
            with self.subTest(change=change):
                rows = [dict(row) for row in self.jobs[workflow]]
                if change == "missing":
                    rows.pop()
                elif change == "duplicate":
                    rows.append(rows[0])
                elif change == "skipped":
                    rows[0]["conclusion"] = "skipped"
                else:
                    next(row for row in rows if row["name"].startswith("Rust checks"))["steps"] = []
                with patch.dict(self.jobs, {workflow: rows}), self.assertRaises(c.Refusal):
                    c.verify_push(DELIVERED, self.request)


class PolicyTests(unittest.TestCase):
    def setUp(self):
        self.app = 42
        self.protection = {"id": 28073073, "enforcement": "active", "bypass_actors": [], "rules": [
            {"type": "pull_request", "parameters": {"allowed_merge_methods": ["squash"]}},
            {"type": "required_status_checks", "parameters": {
                "strict_required_status_checks_policy": True, "required_status_checks":
                    [{"context": ctx, "integration_id": 15368} for ctx in c.REQUIRED] +
                    [{"context": "Delivery lane", "integration_id": self.app}]}}]}
        self.restriction = {"enforcement": "active", "bypass_actors": [
            {"actor_type": "Integration", "actor_id": self.app, "bypass_mode": "pull_request"}]}
        self.effective = [{"type": "pull_request", "ruleset_id": 28073073, "ruleset_source": c.REPO},
                          {"type": "update", "ruleset_id": 2, "ruleset_source": c.REPO}]
        self.responses = {"rules/branches/main?per_page=100": self.effective,
                          "rulesets/28073073": self.protection, "rulesets/2": self.restriction}

    def verify(self):
        with patch.object(c, "api", side_effect=self.responses.__getitem__):
            c.verify_policy(self.app)

    def test_exclusive_updater_still_obeys_g2(self):
        self.verify()
        self.protection["bypass_actors"] = self.restriction["bypass_actors"]
        with self.assertRaises(c.Refusal):
            self.verify()

    def test_second_actor_and_unbound_context_refused(self):
        self.restriction["bypass_actors"].append({"actor_type": "RepositoryRole"})
        with self.assertRaises(c.Refusal):
            self.verify()
        self.restriction["bypass_actors"].pop()
        self.protection["rules"][1]["parameters"]["required_status_checks"][-1]["integration_id"] = 15368
        with self.assertRaises(c.Refusal):
            self.verify()


if __name__ == "__main__":
    unittest.main()
