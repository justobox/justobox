"""Acceptance cases sharing an isolated Compose fixture and disposable database."""

import unittest
from fixtures import ComposeStack


class Foundation(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.stack = ComposeStack()
        cls.addClassCleanup(cls.stack.close)
        cls.stack.start()

    def test_when_migrations_are_repeated_runtime_can_still_read_schema_version(self):
        self.stack.compose("run", "--rm", "--no-deps", "migrate")
        self.assertIn("schema_version=3", self.stack.wait_until_readiness_is(200))

    def test_when_authentication_migration_is_missing_readiness_is_unavailable(self):
        self.stack.sql("DELETE FROM julim.schema_version WHERE version = 3")
        try:
            self.assertEqual(self.stack.readiness()[0], 503)
        finally:
            self.stack.compose("run", "--rm", "--no-deps", "migrate")

    def test_when_using_application_roles_administrator_privileges_are_unavailable(self):
        roles = self.stack.sql(
            "SELECT rolname,rolsuper,rolcreatedb,rolcreaterole FROM pg_roles "
            "WHERE rolname IN ('julim_migrator','julim_runtime')"
        )
        self.assertIn("julim_migrator|f|f|f", roles)
        self.assertIn("julim_runtime|f|f|f", roles)

    def test_when_using_runtime_role_schema_can_be_read_but_not_changed(self):
        privileges = self.stack.sql(
            "SELECT has_table_privilege('julim_runtime','julim.schema_version','SELECT'),"
            "has_table_privilege('julim_runtime','julim.schema_version','INSERT'),"
            "has_schema_privilege('julim_runtime','julim','CREATE'),"
            "has_database_privilege('julim_runtime','julim','CREATE'),"
            "has_database_privilege('julim_runtime','julim','TEMP')"
        )
        self.assertIn("t|f|f|f|f", privileges)

    def test_when_database_stops_readiness_fails_and_recovers_after_restart(self):
        self.stack.compose("stop", "db")
        try:
            self.stack.wait_until_readiness_is(503)
        finally:
            self.stack.compose("start", "db")
        self.stack.wait_until_readiness_is(200)

    def test_when_containers_are_replaced_committed_data_remains_readable(self):
        self.stack.sql(
            "CREATE TABLE julim.persistence_probe(value text); "
            "INSERT INTO julim.persistence_probe VALUES ('survived')"
        )
        self.stack.replace_container("db")
        self.stack.replace_container("app")
        self.assertIn("survived", self.stack.sql("SELECT value FROM julim.persistence_probe"))


if __name__ == "__main__":
    unittest.main()
