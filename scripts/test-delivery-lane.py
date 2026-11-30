"""Focused tests for the delivery-lane decision and its publisher."""

import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("lane", Path(__file__).with_name("delivery-lane.py"))
lane = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lane)

REPO = {"full_name": lane.REPO}
RUN_URL = f"https://github.com/{lane.REPO}/actions/runs/1"


def pull(number, *, labelled=False, sha=None, head_repo=REPO, base_ref="main", base_repo=REPO):
    return {
        "number": number,
        "base": {"ref": base_ref, "repo": base_repo},
        "head": {"sha": sha or f"{number:x}".rjust(40, "a"), "repo": head_repo},
        "labels": [{"name": lane.LABEL}] if labelled else [{"name": "documentation"}],
    }


def states(raw):
    decisions, errors = lane.evaluate(raw)
    return {number: (state, text) for _, state, text, number in decisions}, errors


class LaneDecisionTests(unittest.TestCase):
    def test_no_holder_fails_every_pull(self):
        result, errors = states([pull(1), pull(2)])
        self.assertEqual(errors, [])
        self.assertEqual({state for state, _ in result.values()}, {"failure"})
        self.assertIn("No holder", result[1][1])

    def test_single_holder_passes_alone(self):
        result, _ = states([pull(1), pull(2, labelled=True), pull(3)])
        self.assertEqual(result[2][0], "success")
        for other in (1, 3):
            self.assertEqual(result[other][0], "failure")
            self.assertIn("Lane held by #2", result[other][1])

    def test_moving_the_label_moves_success(self):
        before, _ = states([pull(1, labelled=True), pull(2)])
        after, _ = states([pull(1), pull(2, labelled=True)])
        self.assertEqual((before[1][0], before[2][0]), ("success", "failure"))
        self.assertEqual((after[1][0], after[2][0]), ("failure", "success"))

    def test_two_holders_contest_and_both_fail(self):
        result, _ = states([pull(4, labelled=True), pull(5, labelled=True), pull(6)])
        self.assertEqual({state for state, _ in result.values()}, {"failure"})
        self.assertIn("#4, #5", result[4][1])

    def test_fork_head_cannot_hold_the_lane(self):
        fork = {"full_name": "someone/psyche"}
        result, _ = states([pull(7, labelled=True, head_repo=fork), pull(8)])
        self.assertEqual(result[7][0], "failure")
        self.assertIn("No holder", result[8][1])

    def test_deleted_fork_head_is_not_same_repo(self):
        result, _ = states([pull(9, labelled=True, head_repo=None)])
        self.assertEqual(result[9][0], "failure")

    def test_other_bases_are_not_judged(self):
        result, errors = states([pull(10, base_ref="release"), pull(11, base_repo={"full_name": "x/y"}), pull(12)])
        self.assertEqual(set(result), {12})
        self.assertEqual(errors, [])

    def test_malformed_sha_is_reported_without_blocking_others(self):
        for sha in ("A" * 40, "a" * 39, "not-a-sha"):
            with self.subTest(sha=sha):
                result, errors = states([pull(13, labelled=True, sha=sha), pull(14, labelled=True)])
                self.assertEqual(set(result), {14})
                self.assertEqual(result[14][0], "success")
                self.assertEqual(errors, ["pull request #13 has an invalid head SHA"])

    def test_descriptions_fit_the_status_limit(self):
        many = [pull(n, labelled=True) for n in range(100000, 100040)]
        decisions, _ = lane.evaluate(many)
        self.assertTrue(all(len(text) <= lane.MAX_DESCRIPTION for _, _, text, _ in decisions))


class LanePublishTests(unittest.TestCase):
    def test_publishes_one_status_per_open_head(self):
        raw = [pull(1, labelled=True), pull(2)]
        with patch.object(lane, "open_pulls", return_value=raw), \
                patch.object(lane, "_gh", return_value="") as gh, \
                patch.dict(lane.os.environ, {"RUN_URL": RUN_URL}):
            self.assertEqual(lane.main(), 0)
        posted = {call.args[3]: call.args for call in gh.call_args_list}
        self.assertEqual(set(posted), {f"repos/{lane.REPO}/statuses/{p['head']['sha']}" for p in raw})
        for args in posted.values():
            self.assertIn(f"context={lane.CONTEXT}", args)
            self.assertIn(f"target_url={RUN_URL}", args)

    def test_invalid_head_fails_the_run_after_publishing(self):
        raw = [pull(1, sha="bad"), pull(2, labelled=True)]
        with patch.object(lane, "open_pulls", return_value=raw), \
                patch.object(lane, "_gh", return_value="") as gh, \
                patch.dict(lane.os.environ, {"RUN_URL": RUN_URL}):
            self.assertEqual(lane.main(), 1)
        self.assertEqual(gh.call_count, 1)

    def test_foreign_run_url_is_refused(self):
        with patch.dict(lane.os.environ, {"RUN_URL": "https://example.com/run"}), \
                patch.object(lane, "open_pulls") as listing:
            with self.assertRaises(lane.LaneError):
                lane.main()
            listing.assert_not_called()


if __name__ == "__main__":
    unittest.main()
