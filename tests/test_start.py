"""Acceptance cases for deployment credentials; no Docker needed."""

import os
import stat
import unittest
from automation_fixtures import Deployment


class Credentials(unittest.TestCase):
    def setUp(self):
        self.deployment = Deployment()
        self.addCleanup(self.deployment.close)

    def given_credentials_are_prepared(self):
        result = self.deployment.prepare()
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout + result.stderr

    def test_when_prepared_each_role_receives_a_unique_secret_without_disclosure(self):
        output = self.given_credentials_are_prepared()
        values = self.deployment.secrets()
        self.assertEqual(len(set(values)), 3)
        for value in values:
            self.assertRegex(value, rb"^[a-f0-9]{64}$")
            self.assertNotIn(value.decode(), output)

    def test_when_prepared_again_existing_credentials_are_preserved(self):
        self.given_credentials_are_prepared()
        before = self.deployment.secrets()
        self.given_credentials_are_prepared()
        self.assertEqual(before, self.deployment.secrets())

    @unittest.skipIf(os.name == "nt", "Unix modes; Windows uses an ACL")
    def test_when_credentials_are_prepared_compose_can_mount_them_from_a_private_directory(self):
        self.given_credentials_are_prepared()
        (self.deployment.directory / "migrator").chmod(0o600)
        self.given_credentials_are_prepared()
        self.assertEqual(stat.S_IMODE(self.deployment.directory.stat().st_mode), 0o700)
        for path in self.deployment.directory.iterdir():
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o644)

    @unittest.skipIf(os.name == "nt", "Unix bind-mount permissions")
    def test_when_a_secret_is_linked_startup_preserves_the_target_permissions(self):
        self.given_credentials_are_prepared()
        migrator = self.deployment.directory / "migrator"
        runtime = self.deployment.directory / "runtime"
        runtime.unlink()
        migrator.chmod(0o600)
        os.link(migrator, runtime)
        self.assertNotEqual(self.deployment.prepare().returncode, 0)
        self.assertEqual(stat.S_IMODE(migrator.stat().st_mode), 0o600)

    def test_when_one_secret_is_missing_startup_refuses_to_rotate_it(self):
        self.given_credentials_are_prepared()
        missing = self.deployment.directory / "runtime"
        missing.unlink()
        self.assertNotEqual(self.deployment.prepare().returncode, 0)
        self.assertFalse(missing.exists())

    def test_when_secret_contains_newline_startup_rejects_it_without_disclosure(self):
        self.given_credentials_are_prepared()
        secret = "a" * 64 + "\n"
        (self.deployment.directory / "runtime").write_text(secret)
        result = self.deployment.prepare()
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn(secret.strip(), result.stderr)


if __name__ == "__main__":
    unittest.main()
