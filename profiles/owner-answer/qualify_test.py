"""Disposable runner controls. These never qualify a candidate."""
import hashlib
from pathlib import Path
import tempfile
import unittest

import qualify


class Runner(unittest.TestCase):
    def setUp(self):
        private = tempfile.TemporaryDirectory()
        self.addCleanup(private.cleanup)
        self.base = Path(private.name).resolve()
        self.exe = self.base / "cohort"
        self.exe.write_bytes(b"#!/bin/sh\nexit 3\n")
        self.exe.chmod(0o700)
        self.pin = hashlib.sha256(self.exe.read_bytes()).hexdigest()
        self.out = self.base / "campaign"

    def test_preflight_never_overwrites_evidence(self):
        qualify.preflight(self.exe, self.pin, self.out)
        self.assertFalse(self.out.exists())
        self.out.write_bytes(b"first failure")
        with self.assertRaisesRegex(SystemExit, "destination"):
            qualify.preflight(self.exe, self.pin, self.out)
        self.assertEqual(self.out.read_bytes(), b"first failure")
        self.out.unlink()
        self.out.symlink_to(self.base / "absent")
        with self.assertRaisesRegex(SystemExit, "destination"):
            qualify.preflight(self.exe, self.pin, self.out)

    def test_require_reviewed_binary_and_private_parent(self):
        link = self.base / "link"
        link.symlink_to(self.exe)
        for exe, pin, dest in ((link, self.pin, self.out), (self.exe, "0" * 64, self.out),
                               (self.base, self.pin, self.out), (self.exe, self.pin, Path.cwd() / "out"),
                               (self.exe, self.pin, self.base / "missing" / "run")):
            with self.subTest(exe=exe, dest=dest), self.assertRaises(SystemExit):
                qualify.preflight(exe, pin, dest)
        self.base.chmod(0o755)
        with self.assertRaisesRegex(SystemExit, "destination"):
            qualify.preflight(self.exe, self.pin, self.out)
        self.base.chmod(0o700)
        self.exe.chmod(0o600)
        with self.assertRaisesRegex(SystemExit, "executable"):
            qualify.preflight(self.exe, self.pin, self.out)

    def test_binary_identity_is_stable_across_reads(self):
        identity = qualify.executable_identity(self.exe, self.pin)
        self.assertEqual(identity, qualify.executable_identity(self.exe, self.pin))
        other = self.base / "replacement"
        other.write_bytes(self.exe.read_bytes())
        other.chmod(0o700)
        other.replace(self.exe)
        with self.assertRaisesRegex(SystemExit, "changed"):
            qualify.check_executable(self.exe, self.pin, identity)
        self.exe.write_bytes(b"changed executable")
        with self.assertRaisesRegex(SystemExit, "mismatch"):
            qualify.executable_identity(self.exe, self.pin)

    def test_source_drift_or_dirty_checkout_stops_collection(self):
        from unittest.mock import patch

        pin = ("a" * 40, "b" * 40)
        for prefix, status, actual in (("", "", pin), ("", "?? extra", pin),
                                       ("child/", "", pin), ("", "", ("c" * 40, pin[1])),
                                       ("", "", (pin[0], "c" * 40))):
            with self.subTest(prefix=prefix, status=status, actual=actual), patch(
                    "qualify.subprocess.check_output",
                    side_effect=[prefix, status, "\n".join(actual)]) as git:
                if not prefix and not status and actual == pin:
                    self.assertEqual(qualify.source_identity(pin), pin)
                    self.assertEqual(git.call_count, 3)
                else:
                    with self.assertRaises(SystemExit):
                        qualify.source_identity(pin)
        with patch("qualify.subprocess.check_output", side_effect=OSError("private")):
            with self.assertRaisesRegex(SystemExit, "^cannot inspect source$"):
                qualify.source_identity()

    def install_listing(self, data, exit_code=0):
        self.exe.write_text(
            "#!/bin/sh\n[ \"$1\" = --list ] && [ \"$HOME\" = \"$TMPDIR\" ] || exit 17\n"
            "cat <<'LIST'\n" + data + "LIST\nexit " + str(exit_code) + "\n")
        self.pin = qualify.checksum(self.exe)

    def test_listing_runs_in_private_home_and_requires_the_control_suite(self):
        names = sorted(qualify.REQUIRED)
        good = "".join(f"{name}: test\n" for name in names) + f"\n{len(names)} tests, 0 benchmarks\n"
        self.install_listing(good)
        self.assertEqual(qualify.listing_digest(self.exe), hashlib.sha256(good.encode()).hexdigest())
        for data, code in ((good, 1), (good.replace("vectors:", "other:"), 0),
                           (good.replace("vectors:", "crash_matrix:"), 0),
                           (good.replace("0 benchmarks", "1 benchmark"), 0),
                           ("private detail\n", 0), ("a" * 131073 + "\n", 0)):
            self.install_listing(data, code)
            with self.assertRaisesRegex(SystemExit, "^invalid owner test listing$"):
                qualify.listing_digest(self.exe)

    def test_failure_after_final_write_still_marks_archive_incomplete(self):
        from unittest.mock import patch

        def interrupted(exe, expected, destination, *pins):
            (destination / "manifest.jsonl").write_text("last line\n")
            raise KeyboardInterrupt()

        with patch("qualify.listing_digest", return_value="f" * 64), \
                patch("qualify.source_identity", return_value=("a" * 40, "b" * 40)), \
                patch("qualify.collect", side_effect=interrupted), self.assertRaises(KeyboardInterrupt):
            qualify.run(self.exe, self.pin, self.out)
        self.assertTrue((self.out / "INCOMPLETE").exists())
        self.assertTrue((self.out / "manifest.jsonl").exists())
        self.assertEqual(self.out.stat().st_mode & 0o777, 0o700)
        with self.assertRaisesRegex(SystemExit, "destination"):
            qualify.run(self.exe, self.pin, self.out)

    def test_real_nonzero_exit_retains_log_and_invalidates_run(self):
        import json
        from unittest.mock import patch

        with patch("qualify.listing_digest", return_value="f" * 64), \
                patch("qualify.source_identity", return_value=("a" * 40, "b" * 40)), \
                self.assertRaisesRegex(SystemExit, "failed cohort"):
            qualify.run(self.exe, self.pin, self.out)
        self.assertTrue((self.out / "INCOMPLETE").exists())
        self.assertTrue((self.out / "00000.log").is_file())
        row = json.loads((self.out / "manifest.jsonl").read_text())
        self.assertEqual(row["code"], 3)
        self.assertIs(row["complete"], False)
        self.assertEqual(row["runtime"], qualify.runtime_info())
        self.assertEqual(set(row["runtime"]), {"system", "machine", "release", "python", "implementation"})
        self.assertEqual((row["version"], row["listing"], row["seed"], row["threads"], row["timeout"]),
                         (2, "f" * 64, 0, 1, 300))

    def test_interrupted_pass_records_only_bounded_diagnostics(self):
        import json
        import subprocess
        from unittest.mock import patch

        for index, (error, reason) in enumerate((
                (subprocess.TimeoutExpired("private", 300), "timeout"),
                (KeyboardInterrupt(), "interrupted"),
                (OSError("private"), "launch_failed"))):
            def fail(*args, **kwargs):
                self.assertEqual(kwargs["timeout"], 300)
                kwargs["stdout"].write(b"private detail")
                raise error

            out = self.base / str(index)
            with self.subTest(reason=reason), patch("qualify.listing_digest", return_value="f" * 64), \
                    patch("qualify.source_identity", return_value=("a" * 40, "b" * 40)), \
                    patch("qualify.subprocess.run", side_effect=fail), \
                    self.assertRaisesRegex(SystemExit, f"pass 0: {reason}"):
                qualify.run(self.exe, self.pin, out)
            self.assertEqual((out / "manifest.jsonl").read_bytes(), b"")
            self.assertTrue((out / "INCOMPLETE").exists())
            receipt = (out / "interrupted.json").read_text()
            self.assertNotIn("private", receipt)
            self.assertEqual(json.loads(receipt), {
                "reason": reason, "index": 0, "sha256": hashlib.sha256(b"private detail").hexdigest(),
            })

    def test_checker_limits_are_enforced_while_collecting(self):
        from unittest.mock import patch

        self.exe.write_text("#!/bin/sh\ndd if=/dev/zero bs=1024 count=1025 2>/dev/null\nexit 1\n")
        self.pin = qualify.checksum(self.exe)
        with patch("qualify.listing_digest", return_value="f" * 64), \
                patch("qualify.source_identity", return_value=("a" * 40, "b" * 40)), \
                self.assertRaisesRegex(SystemExit, "oversized_log"):
            qualify.run(self.exe, self.pin, self.out)
        self.assertEqual((self.out / "manifest.jsonl").read_bytes(), b"")
        self.assertTrue((self.out / "INCOMPLETE").exists())

    def test_boundary_arithmetic(self):
        qualify.check_start(1, 10_000_000_000, 5_000_000_000)
        for index, start, last in ((32768, 8, 7), (1, 9, 10), (2, 5_000_000_002, 1)):
            with self.assertRaises(SystemExit):
                qualify.check_start(index, start, last)


if __name__ == "__main__":
    unittest.main()
