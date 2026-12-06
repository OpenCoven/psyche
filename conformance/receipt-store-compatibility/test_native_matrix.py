import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import download_packages as downloads
import native_matrix as matrix


class ArchiveTests(unittest.TestCase):
    def test_only_a_pinned_archive_with_unique_relative_members_is_extracted(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            normal = root / "normal.zip"
            with zipfile.ZipFile(normal, "w") as archive:
                archive.writestr("previous/packages/wrapper.tgz", b"fixture")
            good = hashlib.sha256(normal.read_bytes()).hexdigest()
            matrix.unpack(normal, good, root / "installed")
            self.assertEqual((root / "installed/previous/packages/wrapper.tgz").read_bytes(), b"fixture")
            with self.assertRaisesRegex(ValueError, "digest"):
                matrix.unpack(normal, "0" * 64, root / "wrong")
            for name in ("../escape", "/absolute", "dir\\escape", "C:escape"):
                with self.subTest(name=name):
                    with self.assertRaisesRegex(ValueError, "path"):
                        matrix.check_archive_path(name)
                    with zipfile.ZipFile(normal, "w") as archive:
                        archive.writestr(name, b"fixture")
                    with zipfile.ZipFile(normal) as archive:
                        stored_name = archive.infolist()[0].orig_filename
                    if stored_name != name:
                        # On Windows the standard ZIP writer stores its native separator as a slash.
                        self.assertEqual(stored_name, name.replace("\\", "/"))
                        matrix.check_archive_path(stored_name)
                        continue
                    with self.assertRaisesRegex(ValueError, "path"):
                        matrix.unpack(normal, matrix.digest(normal), root / "rejected")
                    self.assertFalse((root / "rejected").exists())


class ProvenanceTests(unittest.TestCase):
    def test_expired_or_different_artifact_never_downloads(self):
        artifact = {"id": 1, "expired": False, "workflow_run": {"id": 2}, "digest": "sha256:" + "a" * 64,
                    "name": "native-npm-replay-" + "b" * 40}
        with tempfile.TemporaryDirectory() as tmp:
            for changes in ({"expired": True}, {"id": 3}, {"digest": "sha256:" + "c" * 64}, {"workflow_run": {"id": 8}},
                            {"name": "unrelated"}):
                with self.subTest(changes=changes), patch.object(downloads, "get", return_value=artifact | changes):
                    with self.assertRaises(ValueError):
                        downloads.fetch(1, 2, "a" * 64, Path(tmp) / "archive", "b" * 40)
                    self.assertFalse((Path(tmp) / "archive").exists())

    def test_actions_rollback_keeps_redirect_media_type(self):
        contents = b"original ZIP bytes"
        digest = hashlib.sha256(contents).hexdigest()
        info = {"id": 1, "expired": False, "digest": "sha256:" + digest, "workflow_run": {"id": 2},
                "name": "native-npm-replay-source", "size_in_bytes": len(contents)}

        def download(argv, *, stdout, check):
            self.assertNotIn("Accept: application/octet-stream", argv)
            self.assertTrue(argv[-1].endswith("/actions/artifacts/1/zip"))
            stdout.write(contents)

        with tempfile.TemporaryDirectory() as tmp, patch.object(downloads, "get", return_value=info), \
                patch.object(downloads, "verify_producer", return_value="success"), \
                patch.object(downloads.subprocess, "run", side_effect=download):
            out = Path(tmp) / "original.zip"
            result = downloads.fetch(1, 2, digest, out, "source")
            self.assertEqual(result["transport"], "actions")
            self.assertEqual(out.read_bytes(), contents)

    def test_retained_release_is_bound_to_original_tag_and_delivered_tree(self):
        release = {"id": downloads.RELEASE_ID, "tag_name": downloads.RELEASE_TAG, "draft": False}
        ref = {"object": {"type": "commit", "sha": "a" * 40}}
        with patch.object(downloads, "get", side_effect=[release, ref]):
            self.assertIs(downloads.retained_release("a" * 40), release)
        for bad in ({"id": 0}, {"tag_name": "moved"}, {"draft": True}):
            with self.subTest(bad=bad), patch.object(downloads, "get", return_value=release | bad):
                with self.assertRaisesRegex(ValueError, "release identity"):
                    downloads.retained_release("a" * 40)
        with patch.object(downloads, "get", side_effect=[release, ref]):
            with self.assertRaisesRegex(ValueError, "tag differs"):
                downloads.retained_release("b" * 40)

    def test_retained_assets_require_exact_metadata(self):
        artifact, (asset, size) = next(iter(downloads.RELEASE_ASSETS.items()))
        digest = "a" * 64
        correct = {"id": asset, "name": f"{artifact}.zip", "size": size, "digest": "sha256:" + digest,
                   "state": "uploaded"}
        for bad in ({"id": 1}, {"name": "substitute.zip"}, {"size": size + 1}, {"digest": "sha256:" + "b" * 64},
                    {"state": "new"}):
            with self.subTest(bad=bad), patch.object(downloads, "get") as get:
                with self.assertRaisesRegex(ValueError, "retained asset"):
                    downloads.fetch(artifact, 1, digest, Path("unused"), "c" * 40,
                                    {"assets": [correct | bad]})
                get.assert_not_called()

    def test_rollback_input_and_delivered_tree_must_bind(self):
        pins = {"landed": "a" * 40, "package_source": "b" * 40, "previous": matrix.PREVIOUS,
                "archive_sha256": "e" * 64, "artifact_id": 1, "producer_run": 2, "main_push_run": 3}
        repair, delivered = Path("repair"), Path("delivered")
        def read(root, *args):
            if args == ("rev-parse", "HEAD"):
                return pins["landed"] if root == delivered else "d" * 40
            if args[0] == "rev-parse":
                return "c" * 40
            return ""
        with patch.object(matrix, "git", side_effect=read):
            matrix.validate(pins, delivered, repair, "d" * 40)
            for changes in ({"artifact_id": True}, {"producer_run": -1}, {"landed": "bad"},
                            {"previous": "c" * 40}, {"archive_sha256": "a" * 40}):
                with self.subTest(changes=changes), self.assertRaises(ValueError):
                    matrix.validate(pins | changes, delivered, repair, "d" * 40)
            with self.assertRaisesRegex(ValueError, "repair checkout"):
                matrix.validate(pins, delivered, repair, "0" * 40)
        with patch.object(matrix, "git", side_effect=lambda root, *args: "e" * 40 if args == ("rev-parse", "HEAD^{tree}") else read(root, *args)):
            with self.assertRaisesRegex(ValueError, "delivered tree"):
                matrix.validate(pins, delivered, repair, "d" * 40)


if __name__ == "__main__":
    unittest.main()
