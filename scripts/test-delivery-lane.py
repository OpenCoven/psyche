"""Exercise persisted commit statuses and crash recovery without GitHub credentials."""

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import delivery_lane as lane


def pull(number, *, label=False, sha=None, repo=lane.REPO, base="main"):
    return {
        "number": number, "state": "open", "labels": [{"name": lane.LABEL}] if label else [],
        "base": {"ref": base, "repo": {"full_name": lane.REPO}},
        "head": {"sha": sha or f"{number:040x}", "repo": {"full_name": repo} if repo else None},
    }


class PublisherTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.journal = Path(directory.name) / "statuses.db"
        lane.initialize_journal(self.journal)
        self.pulls = [pull(1, label=True), pull(2)]
        self.statuses = {}
        self.writes = []
        self.interrupt = None
        self.after_write = None
        self.patch("open_pulls", lambda: deepcopy(self.pulls))
        self.patch("current_status", lambda sha, creator_id: self.statuses.get(sha))
        self.patch("post_status", self.post)

    def patch(self, name, replacement):
        mocked = patch.object(lane, name, replacement)
        mocked.start()
        self.addCleanup(mocked.stop)

    def post(self, sha, state, description):
        self.writes.append((sha, state))
        if self.interrupt == ("before", len(self.writes)):
            raise TimeoutError()
        self.statuses[sha] = {"state": state, "description": description}
        self.assertLessEqual(len(self.green()), 1)
        if self.after_write:
            self.after_write(state)
        if self.interrupt == ("after", len(self.writes)):
            raise TimeoutError()

    def green(self):
        return {sha for sha, status in self.statuses.items() if status["state"] == "success"}

    def reconcile(self, number):
        holder = None if number is None else (number, next(p["head"]["sha"] for p in self.pulls if p["number"] == number))
        return lane.reconcile(holder, journal=self.journal, creator_id=789)

    def test_acceptance_refusal_and_release(self):
        self.assertEqual(self.reconcile(1), (1, self.pulls[0]["head"]["sha"]))
        self.assertIn("#1", self.statuses[self.pulls[1]["head"]["sha"]]["description"])
        with self.assertRaises(lane.LaneError):
            self.reconcile(2)
        self.assertEqual(self.green(), set())
        self.reconcile(1)
        self.assertIsNone(self.reconcile(None))
        self.assertEqual(self.green(), set())

    def test_ambiguous_write_in_both_directions(self):
        for source, target in ((1, 2), (2, 1)):
            for position in ("before", "after"):
                for index in (1, 2, 3):
                    with self.subTest(source=source, target=target, position=position, index=index):
                        # Each case has an independent journal and transport.
                        self.journal = self.journal.with_name(f"{source}-{position}-{index}.db")
                        lane.initialize_journal(self.journal)
                        self.statuses.clear()
                        self.interrupt = None
                        self.pulls = [pull(n, label=n == source) for n in (1, 2)]
                        self.reconcile(source)
                        self.writes.clear()
                        self.pulls = [pull(n, label=n == target) for n in (1, 2)]
                        self.interrupt = position, index
                        with self.assertRaises(lane.LaneError):
                            self.reconcile(target)
                        self.assertLessEqual(len(self.green()), 1)
                        self.interrupt = None
                        if position == "before":
                            # No observed acknowledgement proves this write settled.
                            count = len(self.writes)
                            with self.assertRaises(lane.LaneError):
                                self.reconcile(target)
                            self.assertEqual(len(self.writes), count)
                        else:
                            self.reconcile(target)
                            self.assertEqual(self.green(), {f"{target:040x}"})

    def test_retired_grants(self):
        original = self.pulls[0]["head"]["sha"]
        for event in ("close", "rebase", "retarget"):
            with self.subTest(event=event):
                self.pulls = [pull(1, label=True), pull(2)]
                self.reconcile(1)
                changed = pull(1, sha="b" * 40) if event == "rebase" else pull(1, base="other")
                self.pulls = ([changed] if event != "close" else []) + [pull(2, label=True)]
                self.reconcile(2)
                self.assertEqual(self.statuses[original]["state"], "failure")
                self.assertEqual(self.green(), {f"{2:040x}"})

    def test_ineligible_or_incomplete_inventory(self):
        for scenario in ([pull(1)], [pull(1, label=True), pull(2, label=True)],
                         [pull(1, repo="fork/repo", label=True)], [pull(1, repo=None, label=True)],
                         [pull(1, label=True), pull(2, repo="fork/repo", sha=f"{1:040x}")],
                         [pull(1, label=True), pull(2, base="other", sha=f"{1:040x}")],
                         [pull(1, label=True), pull(2, label=True, sha="bad")],
                         [pull(1, label=True), pull(1)], [pull(1, base="other", label=True)]):
            with self.subTest(scenario=scenario):
                self.pulls = [pull(1, label=True)]
                self.reconcile(1)
                self.pulls = scenario
                with self.assertRaises(lane.LaneError):
                    self.reconcile(1)
                self.assertFalse(self.green())

    def test_changed_inventory_after_grant_retracts(self):
        def moved(state):
            if state == "success":
                self.pulls = [pull(1), pull(2, label=True)]
        self.after_write = moved
        with self.assertRaises(lane.LaneError):
            self.reconcile(1)
        self.assertFalse(self.green())

    def test_unavailable_final_inventory_revokes_or_persists_revocation(self):
        for stop in (None, "before", "after"):
            with self.subTest(stop=stop):
                self.journal = self.journal.with_name(f"final-{stop}.db")
                lane.initialize_journal(self.journal)
                self.statuses.clear()
                self.writes.clear()
                self.interrupt = (stop, 4)
                with patch.object(lane, "open_pulls", side_effect=[self.pulls, self.pulls, OSError("unavailable")]):
                    with self.assertRaises(lane.LaneError):
                        self.reconcile(1)
                if stop == "before":
                    # Its late arrival is still possible, so restart cannot authorize a new holder.
                    count = len(self.writes)
                    with self.assertRaises(lane.LaneError):
                        self.reconcile(1)
                    self.assertEqual(len(self.writes), count)
                else:
                    self.assertFalse(self.green())
                    self.assertIsNone(self.reconcile(None))

    def test_changed_inventory_before_grant_withholds(self):
        self.after_write = lambda state: self.pulls.clear()
        with self.assertRaises(lane.LaneError):
            self.reconcile(1)
        self.assertFalse(self.green())

    def test_incomplete_readback_never_authorizes(self):
        self.patch("current_status", lambda sha, creator_id: None)
        with self.assertRaises(lane.LaneError):
            self.reconcile(1)
        self.assertFalse(self.green())

    def test_changed_status_identity_is_refused(self):
        self.reconcile(1)
        count = len(self.writes)
        with self.assertRaises(lane.LaneError):
            lane.reconcile(None, journal=self.journal, creator_id=999)
        self.assertEqual(len(self.writes), count)

    def test_missing_journal_or_identity_refused(self):
        with self.assertRaises(FileExistsError):
            lane.initialize_journal(self.journal)
        with self.assertRaises(lane.LaneError):
            lane.reconcile(None, journal=self.journal.with_suffix(".lost"), creator_id=789)
        with self.assertRaises(lane.LaneError):
            lane.reconcile(None, journal=self.journal, creator_id=0)
        self.assertFalse(self.writes)


class TransportTests(unittest.TestCase):
    def test_identity_bound_status_on_later_page(self):
        def status(creator, context):
            return {"creator": {"id": creator}, "context": context}
        expected = status(42, lane.CONTEXT)
        with patch.object(lane, "_api", return_value=[[status(77, lane.CONTEXT), status(42, "other")], [expected]]) as api:
            self.assertEqual(lane.current_status("a" * 40, 42), expected)
            self.assertEqual(api.call_args.args[:2], ("--paginate", "--slurp"))

    def test_incomplete_pages_refused(self):
        for pages in ([], {}, [[pull(1)], {"error": "failed"}]):
            with patch.object(lane, "_api", return_value=pages), self.assertRaises(lane.LaneError):
                lane.open_pulls()


if __name__ == "__main__":
    unittest.main()
