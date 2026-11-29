from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from review_dependencies import review_package, selected_terms


class AppleBindingReviewTests(unittest.TestCase):
    def test_exact_apple_bindings_are_recorded_as_pending(self):
        for name in ("objc2-core-foundation", "objc2-system-configuration"):
            with self.subTest(name=name):
                self.assertEqual(
                    selected_terms("Zlib OR Apache-2.0 OR MIT", (name, "0.3.2")),
                    "Pending upstream clarification",
                )

    def test_changed_revisions_and_licenses_use_normal_review(self):
        for package in (("objc2-core-foundation", "0.3.3"), ("unrelated", "0.3.2")):
            with self.subTest(package=package):
                self.assertEqual(selected_terms("Zlib OR Apache-2.0 OR MIT", package), "MIT")
        for expression in ("GPL-3.0-only", "MIT OR Apache-2.0 OR LGPL-2.1-or-later"):
            with self.subTest(expression=expression):
                with self.assertRaisesRegex(ValueError, "Unreviewed license"):
                    selected_terms(expression, ("objc2-core-foundation", "0.3.2"))

    def test_pending_package_keeps_available_notices_in_inventory(self):
        with TemporaryDirectory() as directory, patch("review_dependencies.ROOT", Path(directory)):
            source = Path(directory) / "source"
            source.mkdir()
            (source / "README.md").write_text("Upstream binding notice", encoding="utf-8")
            package = {
                "name": "objc2-core-foundation",
                "version": "0.3.2",
                "license": "Zlib OR Apache-2.0 OR MIT",
                "manifest_path": source / "Cargo.toml",
                "repository": "https://github.com/madsmtm/objc2",
            }
            record = review_package(package)
            self.assertEqual(record["Selected"], "Pending upstream clarification")
            preserved = (
                Path(directory) / "target/third-party/crates/objc2-core-foundation-0.3.2/README.md"
            )
            self.assertEqual(preserved.read_text(encoding="utf-8"), "Upstream binding notice")
