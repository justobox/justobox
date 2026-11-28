"""Acceptance cases for the dependency license gate."""

from pathlib import Path
from io import BytesIO
import json
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from review_dependencies import selected_terms, verify_notices
import review_dependencies


class NoticeBuild:
    def __init__(self, root):
        self.root = root
        source = root / "downloaded-crate"
        source.mkdir()
        (source / "LICENSE").write_text("Permission is hereby granted, free of charge")
        self.package = {
            "name": "example",
            "version": "1.0.0",
            "license": "MIT",
            "manifest_path": str(source / "Cargo.toml"),
            "repository": "https://example.com/source",
            "source": "registry+example",
        }

    def generate(self):
        result = SimpleNamespace(stdout=json.dumps({"packages": [self.package]}))
        with patch.object(review_dependencies, "ROOT", self.root):
            with patch.object(review_dependencies.subprocess, "run", return_value=result):
                review_dependencies.main()


class LicenseReview(unittest.TestCase):
    def test_when_cache_includes_apache_only_code_both_selected_grants_are_required(self):
        self.assertEqual(selected_terms("(MIT OR Apache-2.0) AND Apache-2.0"), "MIT AND Apache-2.0")
        with self.assertRaises(ValueError):
            verify_notices("MIT AND Apache-2.0", "Permission is hereby granted, free of charge")

    def test_when_legacy_alternative_allows_mit_its_independent_grant_is_selected(self):
        self.assertEqual(selected_terms("Unlicense/MIT"), "MIT")

    def test_when_the_s3_archive_only_ships_apache_its_exact_release_selects_that_grant(self):
        self.assertEqual(selected_terms("MIT/Apache-2.0", ("object_store", "0.12.4")), "Apache-2.0")
        self.assertEqual(selected_terms("MIT/Apache-2.0", ("another-crate", "0.12.4")), "MIT")
        with self.assertRaises(ValueError):
            selected_terms("MIT AND GPL-2.0-only", ("object_store", "0.12.4"))
        with self.assertRaises(ValueError):
            verify_notices("Apache-2.0", "Permission is hereby granted, free of charge")
        verify_notices("Apache-2.0", "Apache License Version 2.0")

    def test_when_a_crate_grants_apache_only_its_notice_is_required(self):
        self.assertEqual(selected_terms("Apache-2.0"), "Apache-2.0")
        with self.assertRaises(ValueError):
            verify_notices("Apache-2.0", "Permission is hereby granted, free of charge")

    def test_when_bsl_is_an_alternative_the_independent_apache_grant_is_selected(self):
        self.assertEqual(selected_terms("Apache-2.0 OR BSL-1.0"), "Apache-2.0")

    def test_when_zlib_is_an_alternative_independent_mit_terms_are_selected(self):
        self.assertEqual(selected_terms("MIT OR Apache-2.0 OR Zlib"), "MIT")

    def test_when_a_legacy_slash_declaration_offers_mit_its_independent_grant_is_selected(self):
        self.assertEqual(selected_terms("Apache-2.0 / MIT"), "MIT")

    def test_when_android_archive_omits_its_license_the_exact_release_notice_is_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            build = NoticeBuild(Path(directory))
            build.package.update(name="jni", version="0.22.4")
            source = Path(build.package["manifest_path"]).parent
            (source / "LICENSE").unlink()
            (source / "README.md").write_text("Archive omits workspace license")
            notice = b"Permission is hereby granted, free of charge; Copyright jni-rs"
            with patch.object(
                review_dependencies.urllib.request, "urlopen", return_value=BytesIO(notice)
            ) as fetch:
                build.generate()
            self.assertIn("5ae9458a4ec44c5318f37ddc7569c1d4ae8a69e7", fetch.call_args.args[0])
            path = Path(directory) / "target/third-party/crates/jni-0.22.4/LICENSE_MIT.txt"
            self.assertEqual(path.read_bytes(), notice)

    def test_when_unicode_is_the_only_license_its_grant_is_required(self):
        self.assertEqual(selected_terms("Unicode-3.0"), "Unicode-3.0")
        verify_notices("Unicode-3.0", "UNICODE LICENSE V3")
        with self.assertRaises(ValueError):
            verify_notices("Unicode-3.0", "manifest declaration only")

    def test_when_tls_requires_isc_and_apache_both_grants_are_required(self):
        self.assertEqual(selected_terms("Apache-2.0 AND ISC"), "Apache-2.0 AND ISC")
        self.assertEqual(selected_terms("ISC"), "ISC")
        self.assertEqual(selected_terms("Apache-2.0 OR ISC OR MIT"), "MIT")
        for text in ("Apache License Version 2.0", "Permission to use, copy, modify"):
            with self.assertRaises(ValueError):
                verify_notices("Apache-2.0 AND ISC", text)
        verify_notices(
            "Apache-2.0 AND ISC", "Apache License Version 2.0 Permission to use, copy, modify"
        )

    def test_when_bsd_is_the_only_license_its_grant_is_sufficient(self):
        self.assertEqual(selected_terms("BSD-3-Clause"), "BSD-3-Clause")
        verify_notices("BSD-3-Clause", "Neither the name of the copyright holder")
        with self.assertRaises(ValueError):
            verify_notices("BSD-3-Clause", "manifest declaration only")

    def test_when_a_crate_uses_nested_licenses_its_grant_and_attribution_are_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            build = NoticeBuild(Path(directory))
            source = Path(build.package["manifest_path"]).parent
            (source / "LICENSE").unlink()
            (source / "LICENSES").mkdir()
            (source / "LICENSES/MIT.txt").write_text("Permission is hereby granted, free of charge")
            (source / "README.md").write_text("Copyright Example Authors")
            build.generate()
            notices = Path(directory) / "target/third-party/crates/example-1.0.0"
            self.assertTrue((notices / "LICENSES/MIT.txt").is_file())
            self.assertIn("Copyright Example Authors", (notices / "README.md").read_text())

    def test_when_bsd_is_required_it_is_selected_and_its_notice_is_required(self):
        self.assertEqual(
            selected_terms("(Apache-2.0 OR MIT) AND BSD-3-Clause"), "MIT AND BSD-3-Clause"
        )
        with self.assertRaises(ValueError):
            verify_notices("MIT AND BSD-3-Clause", "Permission is hereby granted, free of charge")

    def test_when_notices_are_generated_they_are_build_artifacts_outside_source_inventory(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            NoticeBuild(root).generate()
            self.assertTrue((root / "target/third-party/crates/example-1.0.0/LICENSE").is_file())
            self.assertTrue((root / "target/third-party/crates.csv").is_file())
            self.assertFalse((root / "third-party").exists())

    def test_when_copyleft_is_an_alternative_independent_mit_terms_are_selected(self):
        self.assertEqual(selected_terms("MIT OR Apache-2.0 OR LGPL-2.1-or-later"), "MIT")

    def test_when_unicode_is_required_it_is_retained_alongside_mit(self):
        self.assertEqual(
            selected_terms("(MIT OR Apache-2.0) AND Unicode-3.0"), "MIT AND Unicode-3.0"
        )

    def test_when_terms_are_missing_unknown_or_copyleft_only_inclusion_is_rejected(self):
        for terms in (None, "", "GPL-3.0-only", "MIT AND GPL-2.0-only", "Custom"):
            with self.subTest(terms=terms), self.assertRaises(ValueError):
                selected_terms(terms)

    def test_when_license_grant_is_missing_declaration_alone_does_not_pass(self):
        with self.assertRaises(ValueError):
            verify_notices("MIT", "a manifest says MIT")

    def test_when_unicode_notice_is_missing_mit_grant_alone_does_not_pass(self):
        with self.assertRaises(ValueError):
            verify_notices("MIT AND Unicode-3.0", "Permission is hereby granted, free of charge")


if __name__ == "__main__":
    unittest.main()
