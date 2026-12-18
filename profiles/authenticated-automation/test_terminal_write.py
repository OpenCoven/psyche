"""The installed interruption must synchronize at the terminal write, after verifier exit."""
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import qualify_interrupt as runner
import qualify_role as role


class TerminalWrite(unittest.TestCase):
    def test_missing_checkpoint_fails_and_releases_without_signalling(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            home = SimpleNamespace(root=root, data=root, cfg=root / "config.toml",
                                   action_response=lambda command: (409, {}))
            home.cfg.write_text("")
            with patch.object(runner.QualificationGate, "wait", side_effect=RuntimeError("missing marker")), \
                    patch.object(runner.os, "kill") as signal_process, \
                    self.assertRaisesRegex(RuntimeError, "missing marker"):
                runner.interrupt(home, 42, "before", runner.Lane(False))
            signal_process.assert_not_called()
            self.assertTrue((root / "qualification-gate" / "before-verifier-result.release").is_file())

    def test_checkpoint_uses_selected_extension_and_fresh_markers(self):
        for lane, extension in ((runner.Lane(False), runner.pair.EXTENSION),
                                (runner.Lane(True), runner.outcome.EXTENSION),
                                (role.RoleLane(), role.EXTENSION)):
            with self.subTest(extension=extension), tempfile.TemporaryDirectory() as tmp:
                home = SimpleNamespace(root=Path(tmp).resolve(), cfg=Path(tmp) / "config.toml")
                home.cfg.write_text('schema_version = "psyche.config.v1"\n')
                checkpoint = runner.QualificationGate(home, "before-verifier-result")
                checkpoint.install(home, lane)
                config = home.cfg.read_text()
                self.assertIn(f'[extensions."{extension}".qualificationGate]', config)
                self.assertIn('point = "before-verifier-result"', config)
                self.assertFalse(checkpoint.marker("release").exists())
                checkpoint.marker("reached").touch()
                checkpoint.wait()
                checkpoint.release()
                self.assertTrue(checkpoint.marker("release").is_file())

    def test_reject_missing_entry_early_result_or_surviving_verifier(self):
        rows = {"claims.digest", "entries.digest", "results.digest",
                "claims.verifier", "entries.verifier"}
        for keys, children in ((rows - {"entries.verifier"}, []),
                               (rows | {"results.verifier"}, []),
                               (rows, [(44, "/private/tmp/verifier nonce")])):
            with self.subTest(rows=keys, children=children), \
                    patch.object(runner, "ledger", return_value=(dict.fromkeys(keys), ["attempt"])), \
                    patch.object(runner, "descendants", return_value=children), \
                    self.assertRaises(RuntimeError):
                runner.check_terminal_boundary(None, 42, False)

    def test_only_after_accepts_committed_terminal_result(self):
        rows = dict.fromkeys(("claims.digest", "entries.digest", "results.digest",
                              "claims.verifier", "entries.verifier", "results.verifier"))
        with patch.object(runner, "ledger", return_value=(rows, ["attempt"])), \
                patch.object(runner, "descendants", return_value=[]):
            runner.check_terminal_boundary(None, 42, True)
