"""Exercise persisted controller transitions with an in-memory GitHub substitute."""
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
        with sqlite3.connect(self.path) as db:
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
