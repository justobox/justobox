"""Acceptance cases for the image inventory export boundary."""

from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import review_images


class ImageReview(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        patcher = patch.object(review_images, "ROOT", self.root)
        patcher.start()
        self.addCleanup(patcher.stop)

    def exported_inventories(self):
        return list((self.root / "target/third-party/images").glob("*.tsv"))

    def test_when_evidence_is_complete_each_pinned_image_inventory_is_preserved(self):
        inventory = "package\tversion\nexample\t1.0\n"
        with patch.object(
            review_images.subprocess, "run", return_value=SimpleNamespace(stdout=inventory)
        ):
            review_images.main()
        self.assertEqual(
            {path.stem for path in self.exported_inventories()}, set(review_images.IMAGES)
        )
        for path in self.exported_inventories():
            self.assertEqual(path.read_text(), inventory)
        self.assertFalse((self.root / "third-party").exists())

    def test_when_copyright_evidence_is_missing_export_is_rejected(self):
        with patch.object(
            review_images.subprocess, "run", return_value=SimpleNamespace(stdout="MISSING")
        ):
            with self.assertRaises(ValueError):
                review_images.main()
        self.assertFalse(self.exported_inventories())

    def test_when_docker_fails_no_inventory_is_written(self):
        failure = subprocess.CalledProcessError(1, "docker")
        with patch.object(review_images.subprocess, "run", side_effect=failure):
            with self.assertRaises(subprocess.CalledProcessError):
                review_images.main()
        self.assertFalse(self.exported_inventories())


if __name__ == "__main__":
    unittest.main()
