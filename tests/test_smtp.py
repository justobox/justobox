"""Public SMTP acceptance conditions against an isolated disposable deployment."""

import unittest

from fixtures import ComposeStack
from mailbox_fixtures import backup, restore
from smtp_fixtures import (
    LostAcknowledgementGate,
    SmtpMailbox,
    delay_delivery,
    remove_delivery_delay,
    restart_smtp,
)


class LocalSmtp(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.stack = ComposeStack()
        cls.addClassCleanup(cls.stack.close)
        cls.stack.start()
        cls.stack.sql(
            "INSERT INTO julim.accounts VALUES (3,1,'smtp@example.test',true), "
            "(3,2,'disabled-smtp@example.test',false), (4,1,'other-smtp@example.test',true)"
        )

    def setUp(self):
        self.mailbox = SmtpMailbox(self.stack)
        self.connection = self.mailbox.conversation(self)

    def test_when_mail_with_an_attachment_is_acknowledged_the_original_bytes_are_readable(self):
        self.assertTrue(self.connection.greeting.startswith(b"220"))
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        self.assertEqual(self.mailbox.copies(), 1)

    def test_when_an_unknown_or_disabled_recipient_is_supplied_relay_is_denied(self):
        for recipient in [b"unknown@external.test", b"disabled-smtp@example.test"]:
            self.assertTrue(self.connection.envelope(recipient).startswith(b"550"))
            self.assertTrue(self.connection.command(b"DATA").startswith(b"503"))
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_data_arrives_before_an_envelope_it_is_rejected(self):
        for command in [b"DATA", b"RCPT TO:<smtp@example.test>", b"MAIL FROM:<>"]:
            self.assertTrue(self.connection.command(command).startswith(b"503"))

    def test_when_the_process_crashes_before_commit_no_mail_is_acknowledged_or_retained(self):
        delay_delivery(self.stack)
        self.addCleanup(remove_delivery_delay, self.stack)
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.connection.finish_data(self.mailbox.message)
        self.mailbox.wait_for_pending_insert()
        self.stack.compose("stop", "--timeout", "0", "smtp")
        self.addCleanup(restart_smtp, self.stack)
        self.assertFalse(self.connection.reply().startswith(b"250"))
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_acknowledged_mail_is_followed_by_a_crash_it_remains_readable(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        self.stack.compose("stop", "--timeout", "0", "smtp", "db")
        self.addCleanup(restart_smtp, self.stack)
        self.stack.compose("start", "db")
        self.stack.wait_until_readiness_is(200)
        self.assertEqual(self.mailbox.copies(), 1)

    def test_when_database_is_down_acceptance_fails_temporarily_and_recovers(self):
        self.stack.compose("stop", "db")
        try:
            offline = self.mailbox.conversation(self)
            self.assertTrue(offline.envelope().startswith(b"451"))
        finally:
            self.stack.compose("start", "db")
        self.stack.wait_until_readiness_is(200)
        recovered = self.mailbox.conversation(self)
        self.assertTrue(recovered.envelope().startswith(b"250"))
        self.assertTrue(recovered.send_message(self.mailbox.message).startswith(b"250"))

    def test_when_oversized_mail_is_declared_it_is_rejected_before_upload(self):
        self.connection.command(b"EHLO client.test")
        response = self.connection.command(b"MAIL FROM:<> SIZE=10485761")
        self.assertTrue(response.startswith(b"552"))
        self.assertTrue(self.connection.command(b"DATA").startswith(b"503"))

    def test_when_commands_are_oversized_or_use_bare_lf_the_connection_is_closed(self):
        self.connection.socket.sendall(b"X" * 513 + b"\r\n")
        self.assertTrue(self.connection.reply().startswith(b"500"))
        bare = self.mailbox.conversation(self)
        bare.socket.sendall(b"EHLO client.test\n")
        self.assertTrue(bare.reply().startswith(b"500"))

    def test_when_data_has_oversized_lines_or_non_smtp_bytes_no_mail_is_stored(self):
        for line in [b"x" * 1001, b"a\x00b", b"\xff"]:
            connection = self.mailbox.conversation(self)
            self.assertTrue(connection.envelope().startswith(b"250"))
            connection.begin_data()
            connection.socket.sendall(line + b"\r\n.\r\n")
            self.assertTrue(connection.reply().startswith((b"552", b"554")))
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_envelope_is_reset_or_hello_is_repeated_data_requires_new_recipients(self):
        for reset in [b"RSET", b"HELO client.test", b"EHLO client.test"]:
            self.assertTrue(self.connection.envelope().startswith(b"250"))
            self.assertTrue(self.connection.command(reset).startswith(b"250"))
            self.assertTrue(self.connection.command(b"DATA").startswith(b"503"))

    def test_when_recipient_limit_is_reached_additional_recipients_are_rejected(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        for _ in range(99):
            self.assertTrue(
                self.connection.command(b"RCPT TO:<smtp@example.test>").startswith(b"250")
            )
        self.assertTrue(self.connection.command(b"RCPT TO:<smtp@example.test>").startswith(b"452"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        self.assertEqual(self.mailbox.copies(), 1)

    def test_when_a_session_exceeds_the_command_budget_it_is_closed(self):
        for _ in range(200):
            self.assertTrue(self.connection.command(b"NOOP").startswith(b"250"))
        self.assertTrue(self.connection.reply().startswith(b"421"))

    def test_when_a_committed_reply_is_lost_retry_can_create_a_duplicate(self):
        gate = LostAcknowledgementGate(self.stack)
        self.addCleanup(gate.close)
        sender = gate.conversation(self)
        self.assertTrue(sender.envelope().startswith(b"250"))
        self.assertEqual(sender.send_message(self.mailbox.message), b"")
        self.assertIsNone(gate.failure)
        self.assertTrue(gate.reply.startswith(b"250"))
        self.stack.compose("stop", "--timeout", "0", "smtp")
        restart_smtp(self.stack)
        retry = self.mailbox.conversation(self)
        self.assertTrue(retry.envelope().startswith(b"250"))
        self.assertTrue(retry.send_message(self.mailbox.message).startswith(b"250"))
        self.assertEqual(self.mailbox.copies(), 2)

    def test_when_data_stalls_the_server_returns_a_temporary_failure(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.connection.socket.sendall(b"incomplete")
        self.assertTrue(self.connection.reply().startswith(b"421"))
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_a_command_stalls_the_server_closes_the_connection(self):
        self.connection.socket.sendall(b"EHLO partial")
        self.assertTrue(self.connection.reply().startswith(b"421"))

    def test_when_message_bytes_exceed_the_limit_no_delivery_is_committed(self):
        original = self.stack.sql("SELECT count(*) FROM julim.messages")
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.connection.socket.sendall((b"x" * 998 + b"\r\n") * 10486 + b".\r\n")
        self.assertTrue(self.connection.reply().startswith(b"552"))
        self.assertEqual(self.stack.sql("SELECT count(*) FROM julim.messages"), original)

    def test_when_a_backup_is_restored_acknowledged_smtp_mail_and_its_attachment_are_readable(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        empty = ComposeStack()
        self.addCleanup(empty.close)
        empty.start()
        restore(empty, backup(self.stack))
        recovered = SmtpMailbox(empty)
        recovered.message = self.mailbox.message
        self.assertEqual(recovered.copies(), 1)
        self.assertEqual(recovered.copies(4, 1), 0)

    def test_when_another_tenant_guesses_accepted_mail_it_cannot_read_the_bytes(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        self.assertEqual(self.mailbox.copies(), 1)
        self.assertEqual(self.mailbox.copies(4, 1), 0)

    def test_when_database_stops_during_data_acceptance_is_temporary(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.stack.compose("stop", "db")
        try:
            self.connection.finish_data(self.mailbox.message)
            self.assertTrue(self.connection.reply().startswith(b"451"))
        finally:
            self.stack.compose("start", "db")
        self.stack.wait_until_readiness_is(200)
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_a_client_disconnects_during_data_no_partial_mail_is_retained(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.connection.socket.sendall(self.mailbox.message)
        self.connection.socket.shutdown(1)
        self.assertTrue(self.connection.reply().startswith(b"421"))
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_mail_paths_or_extensions_are_invalid_the_envelope_is_rejected(self):
        self.connection.command(b"EHLO client.test")
        for argument in [
            b"FROM:sender@example.test",
            b"FROM:<a..b@example.test>",
            b"FROM:<sender@example.test>ignored",
            b"FROM:<> SIZE=bad",
        ]:
            self.assertTrue(self.connection.command(b"MAIL " + argument).startswith(b"501"))
        self.assertTrue(self.connection.command(b"MAIL FROM:<> BODY=8BITMIME").startswith(b"555"))
        self.assertTrue(self.connection.command(b"AUTH LOGIN").startswith(b"502"))
        self.assertTrue(self.connection.command(b"STARTTLS").startswith(b"502"))

    def test_when_null_sender_and_mixed_case_commands_are_used_local_mail_is_delivered(self):
        self.assertTrue(self.connection.command(b"ehlo client.test").startswith(b"250"))
        self.assertTrue(self.connection.command(b"mail from:<> size=1024").startswith(b"250"))
        self.assertTrue(self.connection.command(b"rcpt to:<smtp@EXAMPLE.TEST>").startswith(b"250"))
        self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"250"))
        self.assertTrue(self.connection.command(b"DATA").startswith(b"503"))
        self.assertTrue(self.connection.command(b"QUIT").startswith(b"221"))
        self.assertEqual(self.mailbox.copies(), 1)

    def test_when_a_recipient_is_disabled_after_rcpt_the_final_delivery_is_not_confirmed(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.stack.sql("UPDATE julim.accounts SET active=false WHERE address='smtp@example.test'")
        try:
            self.assertTrue(self.connection.send_message(self.mailbox.message).startswith(b"451"))
        finally:
            self.stack.sql(
                "UPDATE julim.accounts SET active=true WHERE address='smtp@example.test'"
            )
        self.assertEqual(self.mailbox.copies(), 0)

    def test_when_data_uses_bare_lf_command_like_content_cannot_escape_the_message(self):
        self.assertTrue(self.connection.envelope().startswith(b"250"))
        self.connection.begin_data()
        self.connection.socket.sendall(b"Subject: bad\n.\nMAIL FROM:<>\r\n")
        self.assertTrue(self.connection.reply().startswith(b"552"))
        self.assertEqual(self.mailbox.copies(), 0)
