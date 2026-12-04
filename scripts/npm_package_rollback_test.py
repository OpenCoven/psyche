"""Regression tests for the SQLite evidence retained by native package rollback."""
import sqlite3
import tempfile
import unittest
from pathlib import Path

from npm_package_rollback import checkpoint_state


class RollbackEvidenceTests(unittest.TestCase):
    def test_committed_wal_rows_and_version_are_observed_before_checkpoint(self):
        with tempfile.TemporaryDirectory() as work:
            db = Path(work) / "state.sqlite3"
            writer = sqlite3.connect(db)
            try:
                writer.execute("PRAGMA journal_mode=WAL")
                writer.execute("CREATE TABLE observations (id INTEGER)")
                writer.commit()
                writer.execute("PRAGMA wal_checkpoint(TRUNCATE)")
                original = checkpoint_state(db)

                writer.execute("INSERT INTO observations VALUES (1)")
                writer.commit()
                with_row = checkpoint_state(db)
                self.assertEqual(original["file_sha256"], with_row["file_sha256"])
                self.assertNotEqual(original["logical_sha256"], with_row["logical_sha256"])

                writer.execute("PRAGMA user_version=2")
                with_version = checkpoint_state(db)
                self.assertEqual(with_row["file_sha256"], with_version["file_sha256"])
                self.assertEqual(with_row["logical_sha256"], with_version["logical_sha256"])
                self.assertEqual((with_row["user_version"], with_version["user_version"]), (0, 2))
            finally:
                writer.close()


if __name__ == "__main__":
    unittest.main()
