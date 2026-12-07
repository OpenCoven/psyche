import subprocess
import unittest
from unittest.mock import patch

from progress import candidate_state, ledger_rows, snapshot


class ProgressTests(unittest.TestCase):
    def test_moved_head_loses_prior_qualification(self):
        reviewed = "a" * 40
        checks = [{"name": "CI", "head_sha": reviewed, "status": "completed",
                   "conclusion": "success", "app": {"id": 12}}]
        rule = [{"context": "CI", "integration_id": 12}]
        row = (f"#123 at `{reviewed}`", "Owner", "Tested", "Next action")
        signed = {"number": 123, "head": {"sha": reviewed}}
        replacement = {"number": 123, "head": {"sha": "b" * 40}}

        self.assertEqual(candidate_state(signed, row, checks, [], rule),
                         "Required checks passed on this head")
        self.assertIn("Awaiting qualification", candidate_state(replacement, row, checks, [], rule))
        self.assertIn("unspecified", candidate_state(signed, ("#123", *row[1:]), checks, [], rule))

    def test_unavailable_ledger_keeps_verified_handoff(self):
        main = "89214ba35d67317bc9c2d13e4a003effb4146a19"

        def read(endpoint):
            if endpoint == "git/ref/heads/main":
                return {"object": {"sha": main}}
            raise subprocess.CalledProcessError(1, "gh")

        with patch("progress.api", side_effect=read), patch(
            "progress.subprocess.check_output", return_value=""
        ) as git:
            output = snapshot()
        self.assertEqual([call.args[0][-1] for call in git.call_args_list],
                         [f"{main}:STATE.md", f"{main}:docs/ROADMAP.md"])
        self.assertIn("Verified handoff", output)
        self.assertIn("Unknown · live queue evidence is unavailable.", output)
        self.assertIn("Unknown · check the last recorded owners", output)

    def test_status_from_other_publisher_cannot_qualify_a_head(self):
        head = "a" * 40
        row = (f"#123 at `{head}`", "Owner", "Tested", "Next action")
        pr = {"number": 123, "head": {"sha": head}}
        checks = [{"name": "CI", "head_sha": head, "status": "completed", "conclusion": "success",
                   "app": {"id": 12, "slug": "github-actions"}}]
        rule = [{"context": "Delivery readiness", "integration_id": 12}]
        status = {"context": "Delivery readiness", "state": "success", "creator": {"login": "unrelated"}}
        self.assertEqual(candidate_state(pr, row, checks, [status], rule),
                         "Awaiting required checks")
        status["creator"]["login"] = "github-actions[bot]"
        self.assertEqual(candidate_state(pr, row, checks, [status], rule),
                         "Required checks passed on this head")

    def test_latest_status_from_the_expected_publisher_controls_qualification(self):
        head = "a" * 40
        row = (f"#123 at `{head}`", "Owner", "Tested", "Next action")
        pr = {"number": 123, "head": {"sha": head}}
        checks = [{"name": "CI", "head_sha": head, "app": {"id": 12, "slug": "github-actions"}}]
        rule = [{"context": "Delivery readiness", "integration_id": 12}]
        status = {"context": "Delivery readiness", "creator": {"login": "github-actions[bot]"}}
        success = {**status, "state": "success", "created_at": "2026-12-04T00:00:00Z"}
        failure = {**status, "state": "failure", "created_at": "2026-12-04T01:00:00Z"}
        for statuses in ([success, failure], [failure, success]):
            with self.subTest(statuses=statuses):
                self.assertEqual(candidate_state(pr, row, checks, statuses, rule), "Awaiting required checks")
        newest_success = {**success, "created_at": "2026-12-04T02:00:00Z"}
        self.assertEqual(candidate_state(pr, row, checks, [failure, newest_success], rule),
                         "Required checks passed on this head")

    def test_stale_ledger_does_not_report_current_ownership_or_checks(self):
        main, old = "a" * 40, "b" * 40
        replies = [{"object": {"sha": main}}, {"body": f"Main is `{old}`\n| #123 | Owner | Evidence | Next |"}]
        with patch("progress.api", side_effect=replies) as github, patch(
            "progress.subprocess.check_output", return_value=""
        ):
            output = snapshot()
        self.assertEqual(github.call_count, 2)
        self.assertIn("Stale · the", output)
        self.assertIn("Unknown · live queue evidence is unavailable.", output)
        self.assertNotIn("Required checks passed", output)

    def test_unavailable_main_is_reported_as_unknown(self):
        with patch("progress.api", side_effect=subprocess.CalledProcessError(1, "gh")):
            output = snapshot()
        self.assertIn("Unknown · main", output)
        self.assertIn("## Blocked and next actions\n\nUnknown", output)


    def test_conflicting_current_check_runs_never_qualify_by_response_order(self):
        head = "a" * 40
        row = (f"#123 at `{head}`", "Owner", "Tested", "Next action")
        pr = {"number": 123, "head": {"sha": head}}
        rule = [{"context": "CI", "integration_id": 12}]
        check = {"name": "CI", "head_sha": head, "status": "completed", "app": {"id": 12}}
        success = {**check, "conclusion": "success"}
        failure = {**check, "conclusion": "failure"}
        for checks in ([success, failure], [failure, success]):
            with self.subTest(checks=checks):
                self.assertIn("conflicting", candidate_state(pr, row, checks, [], rule))
        missing = {"context": "Other check", "integration_id": 12}
        for rules in ([missing, *rule], [*rule, missing]):
            with self.subTest(rules=rules):
                self.assertIn("conflicting", candidate_state(pr, row, [success, failure], [], rules))

    def test_check_run_must_belong_to_the_exact_head(self):
        head = "a" * 40
        row = (f"#123 at `{head}`", "Owner", "Tested", "Next action")
        pr = {"number": 123, "head": {"sha": head}}
        wrong_head = {"name": "CI", "head_sha": "b" * 40, "status": "completed",
                      "conclusion": "success", "app": {"id": 12}}
        rule = [{"context": "CI", "integration_id": 12}]
        self.assertEqual(candidate_state(pr, row, [wrong_head], [], rule), "Awaiting required checks")

    def test_related_ledger_number_cannot_inherit_another_heads_evidence(self):
        head = "a" * 40
        text = f"| #203 at `{head}` (follows #201) | Other owner | Checks | Review |"
        rows = ledger_rows(text)
        pr = {"number": 201, "head": {"sha": head}}
        ci = {"name": "CI", "head_sha": head, "status": "completed", "conclusion": "success", "app": {"id": 12}}
        rule = [{"context": "CI", "integration_id": 12}]
        self.assertNotIn(201, rows)
        self.assertIn("unspecified", candidate_state(pr, rows[203], [ci], [], rule))

    def test_conflicting_primary_ledger_rows_cannot_depend_on_response_order(self):
        line = f"| #123 at `{'a' * 40}` | First owner | Receipt | Review |"
        conflict = f"| #123 at `{'b' * 40}` | Second owner | Other receipt | Review |"
        self.assertEqual(len(ledger_rows(f"{line}\n{line}")), 1)
        for rows in ((line, conflict), (conflict, line)):
            with self.subTest(rows=rows), self.assertRaisesRegex(ValueError, "conflicting ledger"):
                ledger_rows("\n".join(rows))

    def test_snapshot_reads_all_pages_and_renders_pull_requests_once(self):
        main, head = "a" * 40, "b" * 40
        pull = {"number": 123, "title": "Retention [report]", "head": {"sha": head}, "base": {"sha": "c" * 40, "ref": "main"},
                "html_url": "https://github.com/OpenCoven/psyche/pull/123", "draft": True}
        issue = {"number": 124, "html_url": "https://github.com/OpenCoven/psyche/issues/124"}
        rule = {"type": "required_status_checks", "parameters": {"required_status_checks": [
            {"context": "CI", "integration_id": 12}
        ]}}
        check = {"name": "CI", "head_sha": head, "status": "completed", "conclusion": "success",
                 "app": {"id": 12}}
        events = []
        drifted = False
        receipt_body = f"Qualification: passed\n\nRan the acceptance replay on `{head}`."
        review_state, review_body = "COMMENTED", "Qualification: passed"
        receipt_url = "https://github.com/OpenCoven/psyche/pull/123#issuecomment-1"
        ledger = f"Main is `{main}`\n| #123 at `{head}` | PR owner | CI | Review it |\n| #124 | Issue owner | Waiting | Resolve it |"
        roadmap = ("## Progress site milestones\n\n| Milestone | Owner |\n|---|---|\n"
                   "| Plan | Nova |\n| Publish | BunsDev |\n\n## Later\nIgnored")

        def read(endpoint, *, pages=False):
            events.append((endpoint, pages))
            if endpoint == "git/ref/heads/main":
                return {"object": {"sha": main}}
            if endpoint == "issues/comments/7277857173":
                return {"body": ledger}
            if endpoint == "issues/comments/1":
                return {"html_url": receipt_url, "body": receipt_body}
            if endpoint == "pulls/123/reviews/2":
                return {"html_url": "https://github.com/OpenCoven/psyche/pull/123#pullrequestreview-2",
                        "commit_id": head, "state": review_state, "body": review_body}
            if endpoint.startswith("issues?"):
                pr_issue = {**pull, "pull_request": {}}
                return [[pr_issue, issue], [issue]] if pages else [pr_issue, issue]
            if endpoint.startswith("pulls?"):
                second = {**pull, "head": {"sha": "d" * 40}} if drifted else pull
                return [[pull], [second]] if pages else [pull]
            if endpoint.startswith("rules/branches/main?"):
                return [[rule]] if pages else [rule]
            if "/check-runs?" in endpoint:
                return [{"check_runs": []}, {"check_runs": [check]}] if pages else {"check_runs": [check]}
            if "/statuses?" in endpoint:
                return [[]] if pages else []
            raise AssertionError(endpoint)

        def git(args, **kwargs):
            return roadmap if args[-1] == f"{main}:docs/ROADMAP.md" else ""

        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            output = snapshot()
        self.assertEqual(output.count("[#123](https://github.com/OpenCoven/psyche/pull/123)"), 1)
        self.assertEqual(output.count("[#124](https://github.com/OpenCoven/psyche/issues/124)"), 1)
        self.assertIn("Issue owner. Waiting Resolve it", output)
        self.assertIn(r"Retention \[report\]", output)
        self.assertIn("Base differs from the observed main", output)
        self.assertIn("Required checks passed on this head", output)
        self.assertLess(output.index("| Plan | Nova |"), output.index("| Publish | BunsDev |"))
        self.assertEqual([pages for endpoint, pages in events if endpoint.startswith(("issues?", "pulls?", "commits/"))], [True] * 4)
        self.assertIn("Delivery qualification pending", output)
        self.assertNotIn("Qualification recorded in #9", output)

        pull["base"]["sha"] = main
        ledger = ledger.replace(" | CI |", " | [Qualification receipt](https://github.com/OpenCoven/psyche/pull/123#issuecomment-1) |")
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            output = snapshot()
        self.assertIn("Qualification recorded in #9", output)

        pr_ledger = ledger
        pr_comment_url = receipt_url
        receipt_url = "https://github.com/OpenCoven/psyche/issues/124#issuecomment-1"
        ledger = pr_ledger.replace(pr_comment_url, receipt_url)
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            self.assertIn("Qualification recorded in #9", snapshot())
        receipt_url, ledger = pr_comment_url, pr_ledger
        foreign = receipt_url.replace("OpenCoven/psyche", "Other/repo")
        wrong_pr = receipt_url.replace("/pull/123", "/pull/777")
        for link in (foreign, wrong_pr):
            ledger = pr_ledger.replace(receipt_url, link)
            with self.subTest(link=link), patch("progress.api", side_effect=read), patch(
                "progress.subprocess.check_output", side_effect=git
            ):
                self.assertNotIn("Qualification recorded in #9", snapshot())

        ledger = pr_ledger
        receipt_body = f"Qualification: passed\n\nRan a previous head {'d' * 40}."
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            self.assertNotIn("Qualification recorded in #9", snapshot())

        receipt_body = f"The installed acceptance failed on {head} before dispatch."
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            self.assertNotIn("Qualification recorded in #9", snapshot())

        review = "https://github.com/OpenCoven/psyche/pull/123#pullrequestreview-2"
        ledger = pr_ledger.replace(receipt_url, review)
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            self.assertIn("Qualification recorded in #9", snapshot())

        for review_state in ("CHANGES_REQUESTED", "DISMISSED"):
            with self.subTest(review_state=review_state), patch("progress.api", side_effect=read), patch(
                "progress.subprocess.check_output", side_effect=git
            ):
                self.assertNotIn("Qualification recorded in #9", snapshot())

        review_state, review_body = "APPROVED", "Reviewed the exact commit."
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            self.assertIn("Qualification recorded in #9", snapshot())

        drifted = True
        with patch("progress.api", side_effect=read), patch("progress.subprocess.check_output", side_effect=git):
            output = snapshot()
        self.assertIn("Unknown · live queue evidence is unavailable.", output)
        self.assertNotIn("Qualification recorded in #9", output)


if __name__ == "__main__":
    unittest.main()
