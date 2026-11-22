"""SMTP protocol and database fixtures; all resources belong to the test project."""

import secrets
import socket
import threading
import time


class SmtpConversation:
    def __init__(self, stack, address=None):
        if address is None:
            port = stack.compose("port", "smtp", "2525", capture=True).strip().rsplit(":", 1)[1]
            address = ("127.0.0.1", int(port))
        self.socket = socket.create_connection(address, timeout=20)
        self.reader = self.socket.makefile("rb")
        self.greeting = self.reply()

    def reply(self):
        lines = []
        while True:
            line = self.reader.readline(2048)
            if not line:
                return b"".join(lines)
            lines.append(line)
            if line[3:4] != b"-":
                return b"".join(lines)

    def command(self, line):
        self.socket.sendall(line + b"\r\n")
        return self.reply()

    def envelope(self, recipient=b"smtp@example.test"):
        assert self.command(b"EHLO client.test").startswith(b"250")
        assert self.command(b"MAIL FROM:<sender@example.test>").startswith(b"250")
        return self.command(b"RCPT TO:<" + recipient + b">")

    def begin_data(self):
        assert self.command(b"DATA").startswith(b"354")

    def send_message(self, message):
        self.begin_data()
        self.finish_data(message)
        return self.reply()

    def finish_data(self, message):
        stuffed = b"\r\n".join(
            b"." + line if line.startswith(b".") else line for line in message.split(b"\r\n")
        )
        self.socket.sendall(stuffed + b".\r\n")

    def close(self):
        self.reader.close()
        self.socket.close()


class SmtpMailbox:
    def __init__(self, stack):
        self.stack = stack
        marker = secrets.token_hex(8).encode()
        self.message = (
            b"From: sender@example.test\r\nTo: smtp@example.test\r\nMessage-ID: <"
            + marker
            + b"@example.test>\r\nMIME-Version: 1.0\r\n"
            b"Content-Type: multipart/mixed; boundary=part\r\n\r\n"
            b"--part\r\nContent-Type: text/plain\r\n\r\n.dot line\r\n"
            b"--part\r\nContent-Type: application/octet-stream\r\n"
            b"Content-Disposition: attachment; filename=sample.bin\r\n"
            b"Content-Transfer-Encoding: base64\r\n\r\nAP8NCg==\r\n--part--\r\n"
        )

    def copies(self, tenant=3, account=1):
        result = self.stack.sql(
            f"SET ROLE julim_runtime; SET julim.tenant_id='{tenant}'; "
            f"SET julim.account_id='{account}'; "
            "SELECT count(*) FROM julim.messages WHERE raw_message = decode('"
            + self.message.hex()
            + "','hex')"
        )
        return int(result.strip().splitlines()[-1])

    def conversation(self, test):
        connection = SmtpConversation(self.stack)
        test.addCleanup(connection.close)
        return connection

    def wait_for_pending_insert(self):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            waiting = self.stack.sql(
                "SELECT count(*) FROM pg_stat_activity WHERE application_name='julim-smtp' "
                "AND wait_event='PgSleep'"
            )
            if int(waiting.strip()):
                return
            time.sleep(0.05)
        raise AssertionError("SMTP did not reach the uncommitted insert")


def delay_delivery(stack):
    stack.sql(
        "CREATE FUNCTION julim.test_delay() RETURNS trigger LANGUAGE plpgsql AS $$ "
        "BEGIN PERFORM pg_sleep(30); RETURN NEW; END $$; "
        "CREATE TRIGGER test_delay BEFORE INSERT ON julim.messages "
        "FOR EACH ROW EXECUTE FUNCTION julim.test_delay()"
    )


def remove_delivery_delay(stack):
    stack.sql("DROP TRIGGER test_delay ON julim.messages; DROP FUNCTION julim.test_delay()")


def restart_smtp(stack):
    stack.compose("up", "--detach", "--wait", "--no-deps", "smtp")


class LostAcknowledgementGate:
    """Relay a test dialogue but close the client side before forwarding the DATA reply."""

    def __init__(self, stack):
        self.upstream = SmtpConversation(stack)
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(1)
        self.listener.settimeout(20)
        self.reply = None
        self.failure = None
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def conversation(self, test):
        connection = SmtpConversation(None, self.listener.getsockname())
        test.addCleanup(connection.close)
        return connection

    def run(self):
        try:
            downstream, _ = self.listener.accept()
            with downstream, downstream.makefile("rb") as reader:
                downstream.settimeout(20)
                downstream.sendall(self.upstream.greeting)
                self.relay_commands(downstream, reader)
        except OSError as error:
            self.failure = error

    def relay_commands(self, downstream, reader):
        while line := reader.readline(2048):
            self.upstream.socket.sendall(line)
            downstream.sendall(self.upstream.reply())
            if line == b"DATA\r\n":
                self.hold_data_reply(reader)
                return

    def hold_data_reply(self, reader):
        while line := reader.readline(2048):
            self.upstream.socket.sendall(line)
            if line == b".\r\n":
                self.reply = self.upstream.reply()
                return

    def close(self):
        self.listener.close()
        self.thread.join(timeout=2)
        self.upstream.close()
