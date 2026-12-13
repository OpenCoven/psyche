"""Exercise the installed fixture's capability boundary without a live daemon."""

import json
import os
import shutil
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import qualify_installed as fixture
from qualify_protected_close import copied_home


def health(**capabilities):
    return json.dumps(dict(ok=True, apiVersion="coven.daemon.v1", capabilities=capabilities)).encode()


class ProjectEnrollment(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve() / "live"
        root.mkdir(mode=0o700)
        self.home = fixture.Home(root, Path("/fixture/coven"), Path("/fixture/psyche"))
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

    def test_replaced_checkout_is_never_enrolled(self):
        home = self.home
        home.project.rename(home.root / "original")
        home.project.symlink_to(home.user, target_is_directory=True)
        self.invoke.return_value = health(projectsV1=True)
        with self.assertRaises(RuntimeError):
            home.enroll_project()
        self.assertFalse(any("create" in c.args[0] for c in self.invoke.call_args_list))


if __name__ == "__main__":
    unittest.main()
