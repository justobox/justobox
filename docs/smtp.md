# Local SMTP receiver

The increment evidence below records its original verification. Application acceptance tests and their fixtures now live in Rust; see the current [test commands and migration coverage](testing.md). Python tests cover only Python automation.

Stage 2 now has a local SMTP ingress process using the existing Rust binary and transactional mailbox storage. Compose starts it with the application and binds `127.0.0.1:${JUSTOBOX_SMTP_PORT:-2525}`. The database stays on its private network.

This is a restricted development receiver. Any local process can send to known active recipients. It has no user authentication, TLS, outbound delivery, bounce generation, spam controls, or per-tenant disk quotas. Compose keeps this listener private. Ansible provisioning opens port 25 for external delivery trials. See the [internet ingress prerequisites](next-implementation-steps.md) before relying on it for production mail. Recipient lookup prevents external relay; it does not authenticate the message sender. Internet operation remains stage 3.

## Try a delivery

Start the stack with `python3 scripts/start.py` and follow [first-run setup](browser-inbox.md#local-provisioning-and-recovery). Use your administrator email as the local recipient. To provision a separate test recipient manually, choose unused account identifiers and an address. When provisioning on an empty database, acquire the setup advisory lock in the same transaction so manual creation and first-run registration cannot race.

```bash
docker compose exec -T db psql -U justobox_bootstrap -d justobox -v ON_ERROR_STOP=1 <<'SQL'
BEGIN;
SELECT pg_advisory_xact_lock(783684, 1);
INSERT INTO justobox.accounts (tenant_id, account_id, address)
VALUES (1, 2, 'me@example.test');
COMMIT;
SQL
```

Use the Python standard library to send mail to your account address.

```python
from email.message import EmailMessage
import smtplib

message = EmailMessage()
message["From"] = "sender@example.test"
message["To"] = "me@example.test"
message["Subject"] = "Local delivery"
message.set_content("Hello from Justobox's local SMTP test.")
message.add_attachment(b"attachment bytes", maintype="application",
                       subtype="octet-stream", filename="sample.bin")
with smtplib.SMTP("127.0.0.1", 2525) as smtp:
    smtp.send_message(message)
```

Sign in to the [local inbox](browser-inbox.md) to read the message and download its attachment. Tests verify accepted raw messages using the tenant-scoped runtime role. Message bytes preserve MIME attachments and CRLF framing after SMTP dot transparency is removed.

## Protocol and resource boundaries

The receiver supports EHLO, HELO, MAIL FROM, RCPT TO, DATA, RSET, NOOP, QUIT, and the advertised SIZE extension. The reverse path may be empty. Mailbox paths use ASCII dot-atom local parts and DNS-style domains; local-part case is retained and domains are lowercased for directory lookup. Provision addresses with the same domain normalization. Quoted local parts, source routes, address literals, SMTPUTF8, AUTH, STARTTLS, 8BITMIME, and BINARYMIME are unsupported. MIME attachments must use a 7-bit encoding such as base64. This step stores the received DATA bytes; transport trace headers and envelope retention remain Internet-mail work.

Only provisioned active recipients receive `250` at RCPT; unknown or inactive recipients receive `550`. Recipient activity is rechecked during the final transaction. Database failures receive `451`, with no acceptance promise. Failed or missing commits cannot produce a final `250`. The client retains responsibility until it receives successful completion.

Limits are 512-byte command lines including CRLF, 1000-byte DATA lines including CRLF after removing transparency, 10 MiB per message, 100 accepted RCPT commands, and 20 MiB across unique recipient copies. Excess RCPT commands receive `452`; duplicate recipients produce one stored copy. DATA byte and line limits apply even if SIZE is omitted or understates the message. Invalid framing, NUL, and non-ASCII DATA are rejected; malformed/oversized DATA closes the session so that remaining bytes cannot become commands. No extension is advertised that allows binary data or alternate line endings.

There are four workers and sixteen queued sockets per ingress process; overload closes excess connections. Each session has a 200-command budget and a 60-second input lifetime, with a five-second absolute command deadline and a fifteen-second absolute DATA deadline. Writes time out after two seconds. A stalled or disconnected DATA transfer gets temporary `421` closure where transport permits, without storing a partial message. SMTP database connections have two-second connection/statement/lock timeouts and a ten-second transaction timeout. These deliberately short local deadlines and restricted address syntax need review before Internet deployment.

The protocol follows the command sequencing, CRLF framing, transparency, recipient buffering, and acceptance-responsibility model in [RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html), and the SIZE declaration mechanism in [RFC 1870](https://www.rfc-editor.org/rfc/rfc1870.html). This limited development implementation does not claim full SMTP conformance.

## TDD, crash evidence, and reviews

The first public SMTP test failed because Compose had no `smtp` service. The initial implementation then passed thirteen network cases. Direct review found that its twenty-recipient limit was below SMTP's minimum buffer and that stalled DATA received a permanent error. Both regressions were run and failed before raising the shared storage/SMTP budget to 100 and returning temporary `421` for transport interruption. The per-delivery byte budget remains unchanged.

Crash tests use the production binary with no production failure hooks:

- Before commit, a test-only PostgreSQL trigger blocks an insert. The fixture observes that backend waiting, abruptly stops SMTP, and verifies no successful acknowledgement or retained message.
- After a successful DATA reply, abruptly stopping both SMTP and PostgreSQL, then restarting PostgreSQL, preserves the exact message and attachment bytes.
- A local test proxy relays a dialogue but withholds the final `250` from the sending socket. SMTP is then abruptly stopped. Retrying the unacknowledged delivery after restart produces two committed copies. Commit acknowledgement loss is ambiguous; this implementation does not promise exactly-once delivery.
- A consistent mailbox backup restores onto a separate empty migrated instance; the runtime role can read the acknowledged message's exact bytes in its own scope, and another tenant with the same account identifier cannot read it.

Run `cargo test --locked --test deployment -- --ignored --test-threads=2`. Every deployment uses a unique Compose project, disposable volume, and temporary credentials. The failure-delay trigger is installed only in the disposable test database and removed with its volume during fixture cleanup. Acknowledgement loss is injected by a test-only Rust transport proxy.

Security and simplicity review skills were unavailable; direct reviews were performed after passing rounds. The changed trust boundary is unauthenticated local input entering the recipient directory and durable message store. Bound parameters, exact recipient lookup, active-account revalidation, row security, strict CRLF handling, size/count/deadline limits, generic database errors, and private host bindings constrain it. SMTP receives only the runtime credential; it cannot provision accounts or change the schema. The fixed ingress worker budget is separate from HTTP so slow senders do not consume HTTP workers.

The simplicity review retained one binary, one crate, one database, and the existing runtime role. HTTP and SMTP share a small bounded worker helper and the existing database configuration. There is no mail broker, outbound queue, extra blob service, production failpoint system, or new dependency. The separate SMTP process confines its socket, thread, and memory budgets. The existing pinned images, crate graph, and license selections remain unchanged.

Final verification passed 49 Python acceptance cases with one Unix-only permission case skipped on Windows, including 24 SMTP cases. All ten Rust database cases and seven HTTP boundary cases passed in Docker. All-target Clippy with warnings denied, Rust formatting, Ruff complexity checks, and Python formatting checks passed. The Docker license gate verified the unchanged 91-crate inventory. Final direct security and simplicity reviews found no additional changes needed within this local receiver scope. Test containers, networks, disposable database volumes, and temporary credentials were removed.

The subsequent [account authentication boundary](authentication.md) now verifies operator-issued bearer credentials. Stage 2 still needs JMAP Mail, attachment extraction/access, browser login, and a minimal web inbox. The local administrator provisioning example remains an administrator operation rather than an account API.
