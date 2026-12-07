"""Exercise lifecycle commands with disposable Git checkouts and real refs."""

import argparse
import importlib.util
import io
from contextlib import redirect_stdout
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).with_name("task-worktree.py").resolve()

SPEC = importlib.util.spec_from_file_location("task_worktree", SCRIPT)
tool = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = tool
SPEC.loader.exec_module(tool)


class Lifecycle(unittest.TestCase):
    def setUp(self):
        cleanup = tempfile.TemporaryDirectory()
        self.addCleanup(cleanup.cleanup)
        self.root = Path(cleanup.name).resolve()
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
        self.env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(self.root / "config"))
        self.git("init", "-q", "-b", "main", "--template=")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.org")
        (self.repo / ".gitignore").write_text("ignored\n")
        self.git("add", ".gitignore")
        self.git("commit", "-qm", "first")
        self.tip = self.git("rev-parse", "HEAD")
        self.git("update-ref", "refs/remotes/origin/main", self.tip)
        self.task = self.root / "task with spaces"
        self.archive = self.root / "recovery"

    def git(self, *args, cwd=None):
        return subprocess.check_output(
            ["git", *args], cwd=cwd or self.repo, env=self.env, text=True
        ).strip()

    def run_helper(self, *args, code=0, cwd=None):
        result = subprocess.run(
            [sys.executable, "-IB", str(SCRIPT), *map(str, args)],
            cwd=cwd or self.repo, env=self.env, text=True, capture_output=True
        )
        self.assertEqual(result.returncode, code, result.stdout + result.stderr)
        return result.stdout if code == 0 else result.stderr

    def retire(self, *args, tip=None, code=0, cwd=None):
        return self.run_helper(
            "retire", "--branch", "task", "--expect", tip or self.tip,
            "--release-issue", 108, "--archive", self.archive, *args, code=code, cwd=cwd
        )

    def test_counts_and_blocks_capacity_even_with_detached_checkout(self):
        self.git("worktree", "add", "--detach", str(self.task), self.tip)
        for n in range(33):
            self.git("branch", f"fixture/{n}")
        data = json.loads(self.run_helper("inventory", "--json"))
        self.assertEqual(data["counts"]["linked worktrees"], 1)
        self.assertEqual(data["counts"]["local branches"], 33)
        self.assertIn("local branches", self.run_helper("check", code=1))
        self.assertIn("local branches", self.run_helper(
            "create", "--issue", 108, "--branch", "fresh", "--path", self.root / "fresh", code=1
        ))
        self.assertFalse((self.root / "fresh").exists())

    def test_fifteenth_linked_checkout_fits_and_sixteenth_is_refused(self):
        for number in range(14):
            self.git("worktree", "add", "--detach", str(self.root / f"held-{number}"), self.tip)
        self.run_helper("create", "--issue", 9, "--branch", "fifteenth", "--path", self.task)
        self.run_helper("check")
        refused = self.root / "sixteenth"
        self.assertIn("linked worktrees", self.run_helper(
            "create", "--issue", 9, "--branch", "sixteenth", "--path", refused, code=1
        ))
        self.assertFalse(refused.exists())

    def test_create_uses_origin_main_and_rejects_existing_destination(self):
        self.git("commit", "--allow-empty", "-qm", "local only")
        self.run_helper("create", "--issue", 108, "--branch", "task", "--path", self.task)
        self.assertEqual(self.git("rev-parse", "HEAD", cwd=self.task), self.tip)
        self.assertIn("already exists", self.run_helper(
            "create", "--issue", 109, "--branch", "other", "--path", self.task, code=1
        ))

    def test_ignored_content_blocks_retirement(self):
        self.git("worktree", "add", "-b", "task", str(self.task), self.tip)
        (self.task / "ignored").write_text("retained")
        self.assertIn("ignored", self.retire("--worktree", self.task, "--apply", code=1))
        self.assertEqual((self.task / "ignored").read_text(), "retained")

    def test_unique_commit_requires_delivery_proof_and_changed_tip_is_refused(self):
        self.git("switch", "-c", "task")
        self.git("commit", "--allow-empty", "-qm", "unique")
        head = self.git("rev-parse", "HEAD")
        self.git("switch", "main")
        self.assertIn("changed", self.retire("--apply", code=1))
        self.assertIn("delivery", self.retire("--apply", tip=head, code=1))
        self.assertEqual(self.git("rev-parse", "task"), head)
        self.assertFalse(self.archive.exists())

    def test_dry_run_and_retire_restore_the_exact_branch(self):
        self.git("worktree", "add", "-b", "task", str(self.task), self.tip)
        self.assertIn("checked out", self.retire("--apply", code=1))
        self.assertIn("preview", self.retire("--worktree", self.task))
        self.assertTrue(self.task.exists())
        self.assertFalse(self.archive.exists())
        self.retire("--worktree", self.task, "--apply")
        self.assertFalse(self.task.exists())
        self.assertNotIn("task", self.git("branch", "--list"))
        manifest, = self.archive.glob("*/manifest.json")
        bundle = manifest.with_name("tip.bundle")
        self.git("fetch", str(bundle), "refs/heads/task:refs/heads/restored")
        self.assertEqual(self.git("rev-parse", "restored"), self.tip)
        self.assertEqual(json.loads(manifest.read_text())["tip"], self.tip)

    def test_stray_tracking_ref_blocks_but_configured_remote_is_allowed(self):
        self.git("update-ref", "refs/remotes/observations/example", self.tip)
        self.assertIn("stray remote refs", self.run_helper("check", code=1))
        self.git("config", "remote.observations.prune", "true")
        self.assertIn("stray remote refs", self.run_helper("check", code=1))
        self.git("config", "remote.observations.url", str(self.root / "a-remote"))
        self.run_helper("check")

    def test_locked_and_current_worktrees_are_retained(self):
        self.git("worktree", "add", "-b", "task", str(self.task), self.tip)
        self.assertIn("current", self.retire("--worktree", self.task, "--apply", code=1, cwd=self.task))
        self.git("worktree", "lock", str(self.task))
        self.assertIn("locked", self.retire("--worktree", self.task, "--apply", code=1))
        self.assertTrue(self.task.exists())

    def test_explicit_abandonment_archives_undelivered_local_tip(self):
        self.git("switch", "-c", "task")
        self.git("commit", "--allow-empty", "-qm", "owner closed this experiment")
        head = self.git("rev-parse", "HEAD")
        self.git("switch", "main")
        self.retire("--abandoned", "--apply", tip=head)
        manifest, = self.archive.glob("*/manifest.json")
        self.assertEqual(json.loads(manifest.read_text())["delivery"], {"owner_abandoned": True})
        self.git("fetch", str(manifest.with_name("tip.bundle")), "refs/heads/task:refs/heads/restored")
        self.assertEqual(self.git("rev-parse", "restored"), head)

    def test_retire_stray_tracking_ref_with_archive(self):
        ref = "refs/remotes/review/108"
        self.git("update-ref", ref, self.tip)
        args = ("retire-tracking", "--ref", ref, "--expect", self.tip,
                "--release-issue", 108, "--archive", self.archive)
        self.run_helper(*args)
        self.assertEqual(self.git("rev-parse", ref), self.tip)
        self.git("remote", "add", "review", str(self.root / "configured.git"))
        self.assertIn("configured", self.run_helper(*args, "--apply", code=1))
        self.git("config", "--remove-section", "remote.review")
        self.run_helper(*args, "--apply")
        self.assertEqual(self.git("for-each-ref", ref), "")
        manifest, = self.archive.glob("*/manifest.json")
        self.git("fetch", str(manifest.with_name("tip.bundle")), f"{ref}:refs/heads/restored")
        self.assertEqual(self.git("rev-parse", "restored"), self.tip)

    def test_reflog_only_commit_blocks_branch_retirement(self):
        self.git("switch", "-c", "task")
        self.git("commit", "--allow-empty", "-qm", "retain historical tip")
        self.git("reset", "--hard", self.tip)
        self.git("switch", "main")
        self.assertIn("reflog", self.retire("--apply", code=1))
        self.assertEqual(self.git("rev-parse", "task"), self.tip)

    def test_worktree_private_refs_block_retirement(self):
        self.git("worktree", "add", "--detach", str(self.task), self.tip)
        tree = self.git("rev-parse", "HEAD^{tree}")
        private_tip = self.git("commit-tree", tree, "-m", "private worktree history")
        args = ("retire", "--worktree", self.task, "--expect", self.tip,
                "--archive", self.archive, "--release-issue", 108)
        for namespace in ("worktree", "bisect", "rewritten"):
            ref = f"refs/{namespace}/keep"
            self.git("update-ref", ref, private_tip, cwd=self.task)
            self.assertEqual(self.git("for-each-ref", ref), "")
            self.assertIn("worktree-specific refs", self.run_helper(*args, "--apply", code=1))
            self.assertEqual(self.git("rev-parse", ref, cwd=self.task), private_tip)
            self.assertFalse(self.archive.exists())
            self.git("update-ref", "-d", ref, private_tip, cwd=self.task)

    def test_detached_retirement_keeps_main_and_restores_head(self):
        self.git("worktree", "add", "--detach", str(self.task), self.tip)
        self.run_helper("retire", "--worktree", self.task, "--expect", self.tip,
                        "--archive", self.archive, "--release-issue", 108, "--apply")
        self.assertFalse(self.task.exists())
        manifest, = self.archive.glob("*/manifest.json")
        self.git("fetch", str(manifest.with_name("tip.bundle")), "HEAD:refs/heads/restored")
        self.assertEqual(self.git("rev-parse", "restored"), self.tip)
        self.assertEqual(self.git("rev-parse", "main"), self.tip)

    def test_open_pr_base_protects_origin_even_if_head_is_in_a_fork(self):
        origin = {"full_name": "OpenCoven/psyche"}
        fork = {"full_name": "someone/psyche"}
        opened = [{"base": {"repo": origin, "ref": "prerequisite"},
                   "head": {"repo": fork, "ref": "task"}}]
        active, _ = tool.relationships("opencoven/psyche", opened, [])
        self.assertEqual(active, {"refs/heads/prerequisite"})

    def test_squash_evidence_uses_the_exact_tip_and_integration_ancestry(self):
        self.git("switch", "-c", "topic")
        self.git("commit", "--allow-empty", "-qm", "original")
        topic = self.git("rev-parse", "HEAD")
        self.git("switch", "main")
        self.git("commit", "--allow-empty", "-qm", "squash")
        squash = self.git("rev-parse", "HEAD")
        repo = {"full_name": "OpenCoven/psyche"}
        pr = {"head": {"repo": repo, "ref": "topic", "sha": topic},
              "base": {"repo": repo, "ref": "main"}, "merged_at": "2026-12-03T00:00:00Z",
              "number": 108, "merge_commit_sha": squash}
        _, merged = tool.relationships("OpenCoven/psyche", [], [pr])
        with patch.object(tool, "git", side_effect=lambda *args: self.git(*args)), patch.object(
            tool, "ancestor", side_effect=lambda tip, base: subprocess.run(
                ["git", "merge-base", "--is-ancestor", tip, base], cwd=self.repo, env=self.env
            ).returncode == 0
        ), patch.object(tool, "run", side_effect=lambda program, *args, **kw: subprocess.run(
            [program, *args], cwd=self.repo, env=self.env, capture_output=True
        )):
            self.assertEqual(tool.merged_delivery("refs/heads/topic", topic, squash, merged),
                             {"merged_pr": 108, "integration": squash, "ancestor_of": squash})
            self.assertIsNone(tool.merged_delivery("refs/heads/topic", topic, self.tip, merged))
            self.assertIsNone(tool.merged_delivery("refs/heads/topic", squash, squash, merged))
            self.assertIsNone(tool.merged_delivery("refs/heads/other", topic, squash, merged))

    def test_live_check_uses_live_counts_without_needing_pr_evidence(self):
        origin = tool.Origin("https://github.com/OpenCoven/psyche.git", "OpenCoven/psyche",
                             {tool.MAIN: self.tip, "refs/heads/third": self.tip})
        args = argparse.Namespace(action="check", live=True, json=False)
        output = io.StringIO()
        with patch.object(tool.Origin, "read", return_value=origin), patch.object(
            tool, "git", side_effect=self.git
        ), patch.dict(tool.LIMITS, {"origin branches": 0}), redirect_stdout(output):
            with self.assertRaisesRegex(tool.Refusal, "origin branches: 1/0"):
                tool.report(args)
        self.assertIn("origin counts live", output.getvalue())

    def test_publish_caps_new_heads_and_allows_fast_forward_above_cap(self):
        remote = self.root / "origin.git"
        self.git("init", "--bare", "--template=", str(remote))
        ref = "refs/heads/task"
        self.git("switch", "-c", "task")
        self.git("commit", "--allow-empty", "-qm", "work")
        head = self.git("rev-parse", "HEAD")
        heads = {"refs/heads/main": self.tip, "refs/heads/other": self.tip}
        origin = tool.Origin(str(remote), "OpenCoven/psyche", heads)
        args = argparse.Namespace(issue=108, capacity_reason=None)
        with patch.object(tool, "git", side_effect=self.git), patch.object(
            tool.Origin, "read", return_value=origin
        ), patch.dict(tool.LIMITS, {"origin branches": 1}), patch.object(
            tool, "ancestor", side_effect=lambda former, later: self.git(
                "merge-base", former, later
            ) == former
        ):
            with self.assertRaisesRegex(tool.Refusal, "capacity"):
                tool.publish(args)
            self.assertEqual(self.git("for-each-ref", ref, cwd=remote), "")
            self.git("push", str(remote), f"{self.tip}:{ref}")
            heads[ref] = self.tip
            tool.publish(args)
            self.assertEqual(self.git("rev-parse", ref, cwd=remote), head)

    def test_capacity_exception_is_recorded_before_the_single_publication(self):
        remote = self.root / "origin.git"
        self.git("init", "--bare", "-b", "main", "--template=", str(remote))
        self.git("switch", "-c", "task")
        ref = "refs/heads/task"
        origin = tool.Origin(str(remote), "OpenCoven/psyche", {tool.MAIN: self.tip})
        args = argparse.Namespace(issue=108, capacity_reason="Publish verified maintenance.")
        seen = []

        def record(_, issue, reason, target, head, count):
            self.assertEqual(self.git("for-each-ref", ref, cwd=remote), "")
            seen.append((issue, reason, target, head, count))

        with patch.object(tool, "git", side_effect=self.git), patch.object(
            tool.Origin, "read", return_value=origin
        ), patch.dict(tool.LIMITS, {"origin branches": 0}), patch.object(
            tool, "record_capacity_exception", side_effect=record
        ):
            tool.publish(args)
        self.assertEqual(seen, [(108, args.capacity_reason, ref, self.tip, 0)])
        self.assertEqual(self.git("rev-parse", ref, cwd=remote), self.tip)

    def test_remote_lease_refuses_after_another_client_moves_the_ref(self):
        remote = self.root / "origin.git"
        self.git("init", "--bare", "--template=", str(remote))
        ref = "refs/heads/task"
        self.git("push", str(remote), f"HEAD:{ref}")
        self.git("commit", "--allow-empty", "-qm", "concurrent update")
        head = self.git("rev-parse", "HEAD")
        self.git("push", str(remote), f"HEAD:{ref}")
        with patch.object(tool, "git", side_effect=self.git):
            with self.assertRaises(subprocess.CalledProcessError):
                tool.push(str(remote), ref, self.tip, "")
            self.assertEqual(self.git("rev-parse", ref, cwd=remote), head)
            tool.push(str(remote), ref, head, "")
        self.assertEqual(self.git("for-each-ref", ref, cwd=remote), "")


if __name__ == "__main__":
    unittest.main()
