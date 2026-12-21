"""Exercise the installed fixture's capability boundary without a live daemon."""

from contextlib import ExitStack, contextmanager
import json
import os
import shutil
import stat
import subprocess
import sys
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import qualify_installed as fixture
import qualify_protected_close as close
from qualify_protected_close import copied_home

PROFILE = Path(__file__).resolve().parent
STORES = ("home", "user", "data")
CASES = [(backup, key) for backup in (False, True) for key in STORES]


def health(**capabilities):
    return json.dumps(dict(ok=True, apiVersion="coven.daemon.v1", capabilities=capabilities)).encode()


def scratch_layout(test):
    """Mirror the CLI: a disposable scratch directory holding the live home, inside a private parent."""
    temp = tempfile.TemporaryDirectory()
    test.addCleanup(temp.cleanup)
    outer = Path(temp.name).resolve()
    scratch = outer / "scratch"
    scratch.mkdir(mode=0o700)
    root = scratch / "live"
    root.mkdir(mode=0o700)
    return outer, fixture.Home(root, Path("/fixture/coven"), Path("/fixture/psyche"))


class HistoricalReader(unittest.TestCase):
    def setUp(self):
        _, self.home = scratch_layout(self)
        self.issuer = self.home.root / "old-coven"
        self.issuer.write_bytes(b"historic")
        self.expected = {"coven.sqlite3": "current-generation"}
        self.error = b"Error: unsupported ward_audit schema fingerprint\n"

    def check_copy(self, status=1, stderr=None, stdout=b"", *, digests=None, failure=None):
        reply = subprocess.CompletedProcess([], status, stdout, self.error if stderr is None else stderr)
        with patch.object(close.protected, "stored_digests", side_effect=digests or [self.expected]*2), \
             patch.object(subprocess, "run", return_value=reply, side_effect=failure) as run:
            result = close.protected.check_current_copy(self.home, self.issuer, self.expected)
            run.assert_called_once_with([self.issuer, "daemon", "serve"], env=self.home.env,
                                        cwd=self.home.root, capture_output=True, timeout=15, check=False)
            return result

    def test_exact_ward_refusal(self):
        self.assertEqual(self.check_copy(), "unsupported ward_audit schema fingerprint")

    def test_startup_failures_are_not_schema_proof(self):
        for code, err, out in [(0, self.error, b""), (-9, self.error, b""), (1, b"permission denied", b""),
                               (1, b"noise\n" + self.error, b""), (1, self.error, b"unexpected"),
                               (1, b"Error: unsupported Psyche bridge schema fingerprint\n", b"")]:
            with self.subTest(code=code, err=err, out=out), self.assertRaises(AssertionError):
                self.check_copy(code, err, out)
        for error in (FileNotFoundError(), subprocess.TimeoutExpired("daemon", 15)):
            with self.subTest(error=error), self.assertRaises(type(error)):
                self.check_copy(failure=error)

    def test_wrong_generation_and_mutation_fail_closed(self):
        for observations in ([{"coven.sqlite3": "different"}], [self.expected, {}]):
            with self.subTest(observations=observations), self.assertRaises(AssertionError):
                self.check_copy(digests=observations)

    def exercise_profile(self, digest):
        # A current-origin copy must reach the foreground probe, never daemon start.
        home = self.home
        current = home.coven
        consumer = self.issuer.with_name("previous-psyche")
        consumer.write_bytes(b"reader")
        profile = close.protected
        receipt = {"receiptId": "one"}
        bridge = subprocess.CompletedProcess([], 1, b"", b"Error: unsupported Psyche bridge schema fingerprint\n")

        @contextmanager
        def running(instance):
            self.assertEqual(instance.coven, current, "historical issuer started on current state")
            yield

        def operator(instance, verb, *args, **kwargs):
            if instance.psyche == consumer:
                return {"status": "storage_unavailable"}
            if verb == "protected-count":
                return {"status": "observed", "profile": profile.PROFILE, "count": 1, "freshAdmission": False}
            return {"status": "verified", **receipt}

        with ExitStack() as stack:
            def stub(obj, name, **kwargs):
                return stack.enter_context(patch.object(obj, name, **kwargs))

            stub(fixture.Home, "running", new=running)
            stub(fixture.Home, "setup")
            stub(fixture.Home, "public_pin", create=True, new={})
            stub(fixture.Home, "provision", return_value={})
            stub(fixture.Home, "count", return_value=1)
            stub(fixture.Home, "operator", new=operator)
            stub(fixture.Home, "action", side_effect=[{"result": {}}, receipt] + [{"receipt": receipt}]*3)
            stub(fixture, "write_config")
            stub(profile, "report")
            stub(profile, "stored_digests", return_value=self.expected)
            stub(profile, "evidence_counts", return_value={})
            stub(profile, "operator", return_value={"status": "applied"})
            stub(profile, "read_db").return_value.execute.return_value.fetchone.return_value = ("{}",)
            for name in ("configure", "check_protected", "qualify_restored_pair"):
                stub(profile, name)
            stub(close, "check_case")
            stub(subprocess, "run", return_value=bridge)
            probe = stub(profile, "check_current_copy", create=True, return_value="ward refusal")
            control = stub(profile, "matched_history", create=True, return_value={})
            if digest:
                profile.check_digest_rollback(current, home.psyche, self.issuer, consumer, {}, parent=home.root.parent)
            else:
                close.check_predecessors(home, {}, self.issuer, consumer)
            probe.assert_called_once()
            self.assertEqual(probe.call_args.args[1:], (self.issuer, self.expected))
            control.assert_called_once_with(self.issuer, consumer)

    def test_digest_rollback_separates_generations(self):
        self.exercise_profile(True)

    def test_close_rollback_separates_generations(self):
        self.exercise_profile(False)


class ProjectEnrollment(unittest.TestCase):
    def setUp(self):
        _, self.home = scratch_layout(self)
        invocation = patch.object(fixture, "invoke")
        self.invoke = invocation.start()
        self.addCleanup(invocation.stop)

    def test_capable_daemon_receives_only_the_fixture_checkout(self):
        home = self.home
        self.invoke.side_effect = [health(projectsV1=True), b"{}"]
        home.enroll_project()
        probe, create = self.invoke.call_args_list
        args = probe.args[0]
        self.assertEqual(args[args.index("--unix-socket") + 1], home.sock)
        self.assertEqual(args[-1], "http://localhost/api/v1/health")
        self.assertEqual(create.args[0], [home.coven, "project", "create", "--name", "Digest", "--root", home.root / "project"])
        for call in (probe, create):
            self.assertEqual(call.kwargs, dict(env=home.env, cwd=home.root))

    def test_older_daemon_does_not_receive_a_project_command(self):
        for reply in (health(), health(projectsV1=False)):
            self.invoke.reset_mock()
            self.invoke.return_value = reply
            self.home.enroll_project()
            self.invoke.assert_called_once()

    def test_invalid_health_never_falls_back_to_legacy_provisioning(self):
        for reply in (b"{}", b'{"ok":true,"apiVersion":"coven.daemon.v1"}',
                      health(projectsV1=None), health(projectsV1=1), health(projectsV1="false")):
            with self.subTest(reply=reply):
                self.invoke.reset_mock()
                self.invoke.return_value = reply
                with self.assertRaises(RuntimeError):
                    self.home.enroll_project()
                self.invoke.assert_called_once()

    def test_enrollment_failure_stops_before_registration(self):
        self.invoke.side_effect = [health(projectsV1=True), RuntimeError("create failed")]
        with patch.object(self.home, "action") as action:
            with self.assertRaisesRegex(RuntimeError, "create failed"):
                self.home.provision()
            action.assert_not_called()

    def test_copied_stores_keep_checkout_identity_and_restore_after_failure(self):
        home = self.home
        store = home.home / "store"
        store.write_bytes(b"original")
        original = store.stat()
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            with copied_home(home):
                self.assertTrue(os.path.samestat(home.project.stat(), home.project_stat))
                self.assertFalse(os.path.samestat(store.stat(), original))
                store.write_bytes(b"copied")
                raise RuntimeError("interrupted")
        self.assertTrue(os.path.samestat(home.project.stat(), home.project_stat))
        self.assertTrue(os.path.samestat(store.stat(), original))
        self.assertEqual(store.read_bytes(), b"original")

    def test_backup_restores_stores_without_replacing_checkout(self):
        home = self.home
        backup = home.root.with_name("backup")
        store = home.data / "store"
        store.write_bytes(b"before")
        shutil.copytree(home.root, backup)
        store.write_bytes(b"after")
        with copied_home(home, backup):
            self.assertEqual(store.read_bytes(), b"before")
            self.assertTrue(os.path.samestat(home.project.stat(), home.project_stat))
        self.assertEqual(store.read_bytes(), b"after")

    def assert_replacement_refused(self, replace):
        home = self.home
        home.project.rename(home.root / "original")
        replace(home.project)
        self.invoke.return_value = health(projectsV1=True)
        with self.assertRaises(RuntimeError):
            home.enroll_project()
        self.assertFalse(any("create" in c.args[0] for c in self.invoke.call_args_list))

    def test_replaced_checkout_is_never_enrolled(self):
        # An ordinary directory needs no special privilege, so this runs everywhere.
        self.assert_replacement_refused(lambda path: path.mkdir(mode=0o700))

    def test_replacement_link_checkout_is_never_enrolled(self):
        def link(path):
            try:
                path.symlink_to(self.home.user, target_is_directory=True)
            except OSError as error:  # Windows without symlink privilege
                self.skipTest(f"symbolic links unavailable: {error}")

        self.assert_replacement_refused(link)


class Stores:
    """Synthetic originals, an optional matched backup and distinct working-copy markers."""

    def __init__(self, test, backup):
        self.test = test
        self.outer, self.home = scratch_layout(test)
        self.scratch = self.home.root.parent
        self.identity = {}
        for key in STORES:
            nested = self.store(key) / "nested"
            nested.mkdir(mode=0o700)
            (nested / "marker").write_bytes(b"original-" + key.encode())
            self.identity[key] = self.store(key).lstat()
        self.backup = None
        if backup:
            self.backup = self.scratch / "pre-opt-in"
            shutil.copytree(self.home.root, self.backup)
            for key in STORES:
                (self.backup / self.store(key).name / "nested" / "marker").write_bytes(b"backup-" + key.encode())

    def store(self, key):
        return getattr(self.home, key)

    def marker(self, key):
        return self.store(key) / "nested" / "marker"

    def run(self, body=None):
        """Modify every working copy, check the checkout, then run an optional body."""
        test = self.test
        with copied_home(self.home, self.backup):
            for key in STORES:
                seed = b"backup-" if self.backup else b"original-"
                test.assertEqual(self.marker(key).read_bytes(), seed + key.encode())
                test.assertFalse(os.path.samestat(self.store(key).lstat(), self.identity[key]))
                self.marker(key).write_bytes(b"modified-" + key.encode())
            test.assertTrue(os.path.samestat(self.home.project.lstat(), self.home.project_stat))
            if body:
                body()

    def assert_restored(self, keys=STORES):
        for key in keys:
            self.test.assertTrue(os.path.samestat(self.store(key).lstat(), self.identity[key]), key)
            self.test.assertEqual(self.marker(key).read_bytes(), b"original-" + key.encode(), key)
        self.test.assertTrue(os.path.samestat(self.home.project.lstat(), self.home.project_stat))

    def held(self):
        return sorted(self.outer.glob("psyche-copied-home-*"))

    def leftovers(self):
        expected = {self.outer: {"scratch"}, self.scratch: {"live", "pre-opt-in"},
                    self.home.root: {"coven", "home", "project", "data"}}
        return sorted(str(p) for parent, names in expected.items() if parent.exists()
                      for p in parent.iterdir() if p.name not in names)

    def scratch_cleanup(self):
        """What the CLI's outer TemporaryDirectory does at exit."""
        shutil.rmtree(self.scratch)

    def assert_retained(self, error, key):
        """The sole original of ``key`` survives the scratch cleanup, privately and with a recovery record."""
        test, name = self.test, self.store(key).name
        held = error.held
        test.assertEqual(self.held(), [held])
        test.assertTrue(os.path.samestat((held / name).lstat(), self.identity[key]))
        test.assertEqual((held / name / "nested" / "marker").read_bytes(), b"original-" + key.encode())
        record = json.loads((held / close.RECOVERY_RECORD).read_text())
        test.assertEqual(record["status"], "retained")
        test.assertEqual(record["originals"], {name: str(self.store(key))})
        if os.name != "nt":
            test.assertEqual(stat.S_IMODE(held.stat().st_mode), 0o700)
            test.assertEqual(stat.S_IMODE((held / close.RECOVERY_RECORD).stat().st_mode), 0o600)
        self.scratch_cleanup()
        test.assertEqual((held / name / "nested" / "marker").read_bytes(), b"original-" + key.encode())


@contextmanager
def fault(kind, match, partial=None):
    """Fail the first matching rename, rmtree or copytree after an optional partial effect.

    A rename fault covers both ordinary renames and the no-replace restore.
    """
    fired = []
    if kind == "rename":
        targets = [(Path, "rename"), (close, "rename_noreplace")]
    else:
        targets = [(shutil, kind)]

    def wrap(real):
        def injected(*args, **kwargs):
            if not fired and match(*args):
                fired.append(args)
                if partial:
                    partial(*args)
                raise OSError(f"synthetic {kind} failure")
            return real(*args, **kwargs)
        return injected

    with ExitStack() as stack:
        for owner, name in targets:
            stack.enter_context(patch.object(owner, name, wrap(getattr(owner, name))))
        yield fired


def is_held(path):
    return Path(path).parent.name.startswith("psyche-copied-home-")


def is_discard(path):
    return Path(path).parent.name.startswith("copied-home-discard-")


def contains_copy(stores, key):
    """Match removal of the working copy itself or of a directory that holds it."""
    name = stores.store(key).name
    return lambda path, *_: Path(path) == stores.store(key) or (
        Path(path).parent == stores.scratch and (Path(path) / name).is_dir())


class CopiedStoreCleanup(unittest.TestCase):
    """Every cleanup boundary of copied_home, for each store, with and without a matched backup."""

    def test_normal_exit_restores_originals_without_leftovers(self):
        for backup in (False, True):
            with self.subTest(backup=backup):
                stores = Stores(self, backup)

                def body():
                    # While copies are in use, an interrupted run leaves a labelled private holding directory.
                    (held,) = stores.held()
                    record = json.loads((held / close.RECOVERY_RECORD).read_text())
                    self.assertEqual(record["status"], "holding")
                    self.assertEqual(record["originals"], {stores.store(k).name: str(stores.store(k)) for k in STORES})
                    self.assertEqual(sorted(p.name for p in held.iterdir()),
                                     sorted([close.RECOVERY_RECORD, "coven", "home", "data"]))
                    if os.name != "nt":
                        self.assertEqual(stat.S_IMODE(held.stat().st_mode), 0o700)

                stores.run(body)
                stores.assert_restored()
                self.assertEqual(stores.held(), [])
                self.assertEqual(stores.leftovers(), [])

    def test_failure_in_the_case_is_reraised_unchanged(self):
        stores = Stores(self, False)
        failure = AssertionError("case failed")

        def body():
            raise failure

        with self.assertRaises(AssertionError) as raised:
            stores.run(body)
        self.assertIs(raised.exception, failure)
        stores.assert_restored()
        self.assertEqual((stores.held(), stores.leftovers()), ([], []))

    def test_interrupted_copy_at_each_position_restores_every_original(self):
        for backup, key in CASES:
            with self.subTest(backup=backup, store=key):
                stores = Stores(self, backup)

                def partial(source, destination, *_):
                    Path(destination).mkdir(mode=0o700)
                    (Path(destination) / "partial").write_bytes(b"partial")

                with fault("copytree", lambda s, d, *_: Path(d) == stores.store(key), partial) as fired:
                    with self.assertRaisesRegex(OSError, "synthetic copytree"):
                        stores.run(lambda: self.fail("case ran after a failed copy"))
                self.assertTrue(fired)
                stores.assert_restored()
                self.assertEqual((stores.held(), stores.leftovers()), ([], []))

    def test_failed_removal_of_a_partly_removed_copy_keeps_every_original(self):
        for backup, key in CASES:
            with self.subTest(backup=backup, store=key):
                stores = Stores(self, backup)

                def partial(path, *_):
                    copy = Path(path) if Path(path) == stores.store(key) else Path(path) / stores.store(key).name
                    (copy / "nested" / "marker").unlink()

                with fault("rmtree", contains_copy(stores, key), partial) as fired:
                    with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                        stores.run()
                self.assertTrue(fired)
                stores.assert_restored()
                self.assertIsNone(raised.exception.held)
                self.assertEqual(stores.held(), [])
                self.assertIn("working copies", str(raised.exception))
                # Only disposable copies stayed behind, inside the scratch the caller removes.
                stores.scratch_cleanup()
                self.assertEqual(list(stores.outer.iterdir()), [])

    def test_failed_restore_keeps_the_original_outside_the_scratch(self):
        for backup, key in CASES:
            with self.subTest(backup=backup, store=key):
                stores = Stores(self, backup)
                name = stores.store(key).name
                with fault("rename", lambda s, d: is_held(s) and Path(s).name == name) as fired:
                    with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                        stores.run()
                self.assertTrue(fired)
                self.assertFalse(os.path.lexists(stores.store(key)))
                stores.assert_restored([k for k in STORES if k != key])
                stores.assert_retained(raised.exception, key)

    def test_failed_move_of_the_working_copy_keeps_the_original(self):
        for backup, key in CASES:
            with self.subTest(backup=backup, store=key):
                stores = Stores(self, backup)
                target = stores.store(key)
                with fault("rename", lambda s, d: Path(s) == target and is_discard(d)) as fired:
                    with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                        stores.run()
                self.assertTrue(fired)
                self.assertEqual((target / "nested" / "marker").read_bytes(), b"modified-" + key.encode())
                stores.assert_restored([k for k in STORES if k != key])
                stores.assert_retained(raised.exception, key)

    def test_combined_failures_keep_the_case_failure_and_every_cleanup_failure(self):
        stores = Stores(self, True)
        failure = AssertionError("case failed")

        def body():
            raise failure

        with fault("rename", lambda s, d: is_held(s) and Path(s).name == stores.home.data.name) as restore:
            with fault("rmtree", lambda path, *_: Path(path).name.startswith("copied-home-discard-")) as removal:
                with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                    stores.run(body)
        self.assertTrue(restore and removal)
        self.assertIs(raised.exception.__cause__, failure)
        self.assertEqual([name for name, _ in raised.exception.failures], [stores.home.data.name, "working copies"])
        stores.assert_restored(["home", "user"])
        stores.assert_retained(raised.exception, "data")

    def test_replaced_original_is_never_restored(self):
        stores = Stores(self, False)

        def body():
            (held,) = stores.held()
            original = held / stores.home.user.name
            original.rename(held / "moved")
            original.mkdir(mode=0o700)

        with self.assertRaisesRegex(close.CopiedStoresNotRestored, "held original was replaced") as raised:
            stores.run(body)
        self.assertEqual(stores.marker("user").read_bytes(), b"modified-user")
        stores.assert_restored(["home", "data"])
        self.assertEqual(stores.held(), [raised.exception.held])

    def test_unexpected_entry_keeps_the_holding_directory(self):
        stores = Stores(self, False)

        def body():
            (held,) = stores.held()
            (held / "stray").write_bytes(b"stray")

        with self.assertRaisesRegex(close.CopiedStoresNotRestored, "unexpected entries") as raised:
            stores.run(body)
        stores.assert_restored()
        self.assertEqual(stores.held(), [raised.exception.held])
        self.assertEqual((raised.exception.held / "stray").read_bytes(), b"stray")
        record = json.loads((raised.exception.held / close.RECOVERY_RECORD).read_text())
        self.assertEqual((record["status"], record["originals"]), ("retained", {}))
        self.assertIn("unexpected entries", record["failures"][0])

    def test_failed_holding_directory_removal_records_that_nothing_is_held(self):
        stores = Stores(self, False)
        real = Path.rmdir

        def rmdir(path, *args):
            if Path(path).name.startswith("psyche-copied-home-"):
                raise OSError("synthetic rmdir failure")
            return real(path, *args)

        with patch.object(Path, "rmdir", rmdir):
            with self.assertRaisesRegex(close.CopiedStoresNotRestored, "holding directory") as raised:
                stores.run()
        stores.assert_restored()
        held = raised.exception.held
        self.assertEqual(stores.held(), [held])
        record = json.loads((held / close.RECOVERY_RECORD).read_text())
        self.assertEqual((record["status"], record["originals"]), ("retained", {}))
        self.assertIn("synthetic rmdir failure", record["failures"][0])

    def test_failed_record_update_keeps_the_last_usable_record(self):
        stores = Stores(self, False)
        name = stores.home.data.name
        real = Path.write_text
        broken = []

        def write_text(path, text, *args, **kwargs):
            if '"retained"' in text and not broken:
                broken.append(path)
                real(path, text[: len(text) // 2], *args, **kwargs)  # a full disk after truncation
                raise OSError("synthetic write failure")
            return real(path, text, *args, **kwargs)

        with fault("rename", lambda s, d: is_held(s) and Path(s).name == name) as fired:
            with patch.object(Path, "write_text", write_text):
                with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                    stores.run()
        self.assertTrue(fired and broken)
        self.assertEqual([n for n, _ in raised.exception.failures], [name, "recovery record"])
        held = raised.exception.held
        record = json.loads((held / close.RECOVERY_RECORD).read_text())
        self.assertEqual(record["status"], "holding")
        self.assertEqual(record["originals"][name], str(stores.home.data))
        self.assertTrue(os.path.samestat((held / name).lstat(), stores.identity["data"]))
        stores.assert_restored(["home", "user"])

    def test_store_identity_is_taken_before_the_move(self):
        for key in STORES:
            with self.subTest(store=key):
                stores = Stores(self, False)
                name = stores.store(key).name
                real = Path.lstat
                fired = []

                def lstat(path, *args, **kwargs):
                    if not fired and Path(path).name == name:
                        fired.append(path)
                        raise OSError("synthetic lstat failure")
                    return real(path, *args, **kwargs)

                with patch.object(Path, "lstat", lstat):
                    with self.assertRaisesRegex(OSError, "synthetic lstat failure"):
                        stores.run(lambda: self.fail("case ran after a failed move"))
                self.assertTrue(fired)
                stores.assert_restored()
                self.assertEqual((stores.held(), stores.leftovers()), ([], []))

    def test_no_replace_rename_refuses_an_existing_destination(self):
        outer, _ = scratch_layout(self)
        source, destination = outer / "source", outer / "destination"
        source.mkdir(mode=0o700)
        (source / "marker").write_bytes(b"source")
        destination.mkdir(mode=0o700)
        identity = destination.lstat()
        with self.assertRaises(OSError):
            close.rename_noreplace(source, destination)
        self.assertEqual((source / "marker").read_bytes(), b"source")
        self.assertTrue(os.path.samestat(destination.lstat(), identity))
        self.assertEqual(list(destination.iterdir()), [])
        close.rename_noreplace(source, outer / "fresh")
        self.assertEqual((outer / "fresh" / "marker").read_bytes(), b"source")
        self.assertFalse(source.exists())

    def test_recreated_destination_is_never_replaced(self):
        stores = Stores(self, False)
        target = stores.home.user
        real = close.rename_noreplace
        recreated = []

        def rename_noreplace(source, destination):
            if Path(destination) == target and not recreated:
                # A lingering writer recreates the path after the last existence check.
                target.mkdir(mode=0o700)
                recreated.append(target.lstat())
            return real(source, destination)

        with patch.object(close, "rename_noreplace", rename_noreplace):
            with self.assertRaises(close.CopiedStoresNotRestored) as raised:
                stores.run()
        self.assertTrue(recreated)
        self.assertTrue(os.path.samestat(target.lstat(), recreated[0]))
        self.assertEqual(list(target.iterdir()), [])
        stores.assert_restored(["home", "data"])
        stores.assert_retained(raised.exception, "user")

    def test_replacement_link_is_moved_without_following_it(self):
        stores = Stores(self, False)
        outside = stores.outer / "outside"
        outside.mkdir(mode=0o700)
        (outside / "sentinel").write_bytes(b"untouched")

        def body():
            shutil.rmtree(stores.home.data)
            try:
                stores.home.data.symlink_to(outside, target_is_directory=True)
            except OSError as error:  # Windows without symlink privilege
                self.skipTest(f"symbolic links unavailable: {error}")

        stores.run(body)
        stores.assert_restored()
        self.assertEqual((outside / "sentinel").read_bytes(), b"untouched")

    def test_conflicting_destination_is_never_overwritten(self):
        stores = Stores(self, False)
        target = stores.home.user

        real = Path.rename
        reappear_done = []

        def rename(source, destination):
            result = real(source, destination)
            if Path(source) == target and is_discard(destination) and not reappear_done:
                reappear_done.append(True)
                target.mkdir(mode=0o700)
                (target / "intruder").write_bytes(b"intruder")
            return result

        with patch.object(Path, "rename", rename):
            with self.assertRaisesRegex(close.CopiedStoresNotRestored, "working copy reappeared") as raised:
                stores.run()
        self.assertTrue(reappear_done)
        self.assertEqual((target / "intruder").read_bytes(), b"intruder")
        stores.assert_restored(["home", "data"])
        stores.assert_retained(raised.exception, "user")


DRIVER = """
import json, sys
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0, sys.argv[1])
import qualify_protected_close as close
outer, label = Path(sys.argv[2]), sys.argv[3]
with close.scratch_home(Path("/fixture/coven"), Path("/fixture/psyche"), parent=outer) as home:
    for store in (home.home, home.user, home.data):
        (store / "marker").write_text(label + "-" + store.name)
    def failing(real):
        def rename(source, destination):
            if label == "failed" and source.name == home.data.name and source.parent.name.startswith("psyche-copied-home-"):
                raise OSError("synthetic restore failure")
            return real(source, destination)
        return rename
    with patch.object(Path, "rename", failing(Path.rename)), \
            patch.object(close, "rename_noreplace", failing(close.rename_noreplace)), close.copied_home(home):
        print(json.dumps({"copy": (home.data / "marker").read_text()}), flush=True)
        (home.data / "marker").write_text("modified")
    print(json.dumps({"verified": True}), flush=True)
"""


class CopiedStoreProcess(unittest.TestCase):
    """Run through the CLI's own scratch lifetime in a separate interpreter."""

    def run_driver(self, outer, label):
        return subprocess.run([sys.executable, "-B", "-c", DRIVER, str(PROFILE), str(outer), label],
                              capture_output=True, text=True, timeout=60, check=False)

    def test_failed_run_exits_nonzero_and_keeps_a_usable_original_after_exit(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        outer = Path(temp.name).resolve()
        failed = self.run_driver(outer, "failed")
        self.assertNotEqual(failed.returncode, 0, failed.stdout)
        self.assertNotIn("verified", failed.stdout)
        self.assertIn("CopiedStoresNotRestored", failed.stderr)
        (held,) = [p for p in outer.iterdir()]
        self.assertTrue(held.name.startswith("psyche-copied-home-"))
        self.assertEqual(sorted(p.name for p in held.iterdir()), sorted([close.RECOVERY_RECORD, "data"]))
        self.assertEqual((held / "data" / "marker").read_text(), "failed-data")
        record = json.loads((held / close.RECOVERY_RECORD).read_text())
        self.assertEqual((record["status"], list(record["originals"])), ("retained", ["data"]))
        self.assertIn(str(held), failed.stderr)
        if os.name != "nt":
            self.assertEqual(stat.S_IMODE(held.stat().st_mode), 0o700)
        before = (held / "data" / "marker").stat()

        fresh = self.run_driver(outer, "fresh")
        self.assertEqual(fresh.returncode, 0, fresh.stderr)
        self.assertEqual([json.loads(line) for line in fresh.stdout.splitlines()],
                         [{"copy": "fresh-data"}, {"verified": True}])
        self.assertEqual(list(outer.iterdir()), [held])
        self.assertTrue(os.path.samestat((held / "data" / "marker").stat(), before))
        self.assertEqual((held / "data" / "marker").read_text(), "failed-data")

        # Documented disposal once the operator has what they need.
        shutil.rmtree(held)
        self.assertEqual(list(outer.iterdir()), [])


if __name__ == "__main__":
    # Older unittest releases report an empty run as success.
    result = unittest.main(exit=False).result
    sys.exit(0 if result.wasSuccessful() and result.testsRun else 1)
