"""Mailbox storage acceptance checks using disposable, isolated Compose projects."""

import unittest

from fixtures import ComposeStack
from mailbox_fixtures import backup, first_message, restore


def populated_stack(test):
    stack = ComposeStack(overrides=("compose.test.yaml",))
    test.addClassCleanup(stack.close)
    stack.start()
    stack.sql(
        "INSERT INTO julim.accounts (tenant_id,account_id,address) "
        "SELECT 1, n, 'account' || n || '@example.test' FROM generate_series(1, 10) n; "
        "INSERT INTO julim.accounts VALUES (1,102,'other@example.test',true), "
        "(2,202,'other-tenant@example.test',true), (2,2,'same-id@example.test',true), "
        "(2,207,'second-recipient@example.test',true), (1,11,'disabled@example.test',false)"
    )
    stack.compose("run", "--build", "--rm", "--no-deps", "mailbox-tests")
    return stack


class MailboxStorage(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.stack = populated_stack(cls)

    def test_when_committed_mail_survives_container_replacement_bytes_remain_exact(self):
        original = first_message(self.stack)
        self.assertTrue(original.strip())
        self.stack.replace_container("db")
        self.assertEqual(first_message(self.stack), original)

    def test_when_a_backup_is_restored_on_an_empty_instance_mail_remains_exact(self):
        empty = ComposeStack()
        self.addCleanup(empty.close)
        empty.start()
        restore(empty, backup(self.stack))
        self.assertEqual(first_message(empty), first_message(self.stack))
        self.assertEqual(
            self.stack.sql("SELECT count(*) FROM julim.messages"),
            empty.sql("SELECT count(*) FROM julim.messages"),
        )

    def test_when_runtime_has_no_mailbox_context_no_content_is_visible(self):
        result = self.stack.sql("SET ROLE julim_runtime; SELECT count(*) FROM julim.messages")
        self.assertEqual(result.strip().splitlines()[-1], "0")

    def test_when_runtime_queries_without_account_filters_row_security_still_scopes_mail(self):
        result = self.stack.sql(
            "BEGIN; SET LOCAL ROLE julim_runtime; "
            "SELECT set_config('julim.tenant_id','1',true), "
            "set_config('julim.account_id','1',true); "
            "SELECT count(*), bool_and(tenant_id = 1 AND account_id = 1) FROM julim.messages; "
            "COMMIT"
        )
        self.assertIn("1|t", result)

    def test_when_runtime_attempts_account_provisioning_or_message_edits_privileges_deny_it(self):
        result = self.stack.sql(
            "SELECT has_table_privilege('julim_runtime','julim.accounts','INSERT'), "
            "has_table_privilege('julim_runtime','julim.messages','UPDATE'), "
            "has_table_privilege('julim_runtime','julim.messages','DELETE')"
        )
        self.assertEqual(result.strip(), "f|f|f")
