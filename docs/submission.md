# TLS submission and durable external queue

This stage 3 increment accepts authenticated mail over implicit TLS and commits
local deliveries and external queue entries atomically. It does **not** contact
external providers itself. Queued mail remains pending unless an operator enables
the separate [TLS relay worker](outbound.md), which tracks per-recipient outcomes
and retries. Direct Internet delivery, DNS authentication management, queue
recovery exports and automatic certificate renewal remain future work. Do not
expose this development stack to the Internet yet.

## Run locally

Prepare the normal stack with `python3 scripts/start.py`. Supply a PEM certificate
chain and matching unencrypted private key readable by container UID 10001.
Clients must trust the certificate for their chosen hostname. Never deploy the
public test keys in `crates/server/tests/submission_support`.

```bash
export JULIM_TLS_CERT_FILE=/path/to/fullchain.pem
export JULIM_TLS_KEY_FILE=/path/to/private-key.pem
docker compose -f compose.yaml -f compose.submission.yaml --profile submission up --build -d
```

Submission binds loopback port 2465. Clients use implicit TLS (SMTP SSL), not
STARTTLS. AUTH PLAIN requires an initial response: empty authorization identity,
the provisioned account's email address as username, and its operator-issued
64-character bearer token as password. These are the existing expiring, revocable
API tokens; browser passwords and cookies are not accepted. Tokens currently share
API and submission authority; dedicated application-password scopes remain future
work. See [token provisioning](authentication.md).

Only the authenticated address may be used as MAIL FROM; aliases, null senders and
delegation are unsupported. The receiver's ASCII/7-bit MIME, size, line, recipient
and session limits apply. At most three AUTH attempts are allowed per connection.
Authentication is rechecked at MAIL and in the final storage transaction.
Suspension/revocation committed before that transaction prevents acceptance;
concurrent changes serialize with submission. Certificate files load at startup;
replace the submission container after updating them.

Each external submission stores exact DATA bytes, envelope sender, deduplicated
external recipients, owner scope and creation time. Active local recipients receive
mailbox copies in that same transaction. Disabled local recipients fail the whole
transaction. Unknown addresses, including unknown addresses under a hosted domain,
are queued; the relay worker rejects domains found in provisioned account
addresses rather than externally routing unknown hosted recipients.
A final 250 means durable storage, not successful Internet delivery. Retrying after
a lost acknowledgement can create duplicates. The relay worker's initial subset
requires one bare From header
matching the authenticated sender and rejects Bcc, Sender and Resent-* headers.

Pending external mail is limited to 100 messages and 100 MiB per sender account;
capacity checks serialize per account. A full queue, failed authorization, disabled
recipient or storage failure returns a temporary failure without partial delivery.
Only unfinished messages count toward these limits. Runtime queue access is
scoped SELECT/INSERT, with no direct update/delete privilege; narrowly granted
functions record dispatch progress and clean up expired terminal evidence.
The existing mailbox backup fixture does not export the queue.

## Verification

Rust local cases cover TLS authentication sequencing and storage outage. Isolated
Compose cases cover sender restriction, mixed delivery/queue commit, queue isolation
and survival after process kill/restart, revocation during DATA, queue capacity
rollback and disabled-recipient rollback.

```bash
cargo test --locked --test submission
cargo test --locked --test deployment submission:: -- --ignored --test-threads=1
```

The first local run failed because `submission` was an unsupported command; the
two initial local cases passed after adding the listener and authentication gate.
The trickled-handshake test reproduced an absolute-timeout bypass before socket
reads were wrapped with deadline enforcement. The mixed-recipient case reproduced
insufficient runtime row-lock privileges before moving recipient locking into a
narrowly granted function. Review's authenticated-MAIL outage regression reproduced
530 during a database outage before separating temporary 454 from invalid identity.
Security/simplicity skills are unavailable; direct self-review checks authorization,
atomic rollback, bounded workers/timeouts and queue capacity, no credential logging,
and reuse of the existing SMTP parser, worker pool and token infrastructure.
The stable pre-review-fix run passed all 23 affected SMTP/submission deployment
cases. After the MAIL error fix, all six submission deployment cases passed,
including exact queue-byte preservation. After making recovery reconnect instead
of relying on the old session surviving its idle timeout, the focused outage case
passed again. The final local run passed 17 HTTP, seven MIME and four submission
cases; the full ordinary Rust run also passed its five deployment-fixture checks
(database/Compose cases remain explicitly ignored in that ordinary command).
All-target Clippy with warnings denied, Rust formatting, Ruff checks/formatting,
18 Python checks (one Unix-mode check skipped on Windows), the 145-crate license
gate and diff whitespace checks passed.

Independent code and security reviews are closed with no unresolved actionable
findings. Code review's transient-MAIL error and recovery-fixture timeout findings
were fixed and received focused re-review; security also reviewed the error fix.
Earlier runs during implementation included Docker build/test failures from
changing snapshots; the successful fixed-snapshot runs above supersede those
attempts. No external-provider delivery or production readiness is claimed.
