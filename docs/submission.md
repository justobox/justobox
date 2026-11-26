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
concurrent changes serialize with submission. Manual certificate files load at startup.
Restart the submission process after updating them.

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

## Managed certificates

For a directly supervised submission process, create a private generation
directory owned by the service account. Set these variables for both the
installer and listener:

- `JULIM_TLS_GENERATIONS` is the private generation directory. On Unix, use mode
  0700. On Windows, restrict the directory ACL to the service account and
  administrators. Use parent directories writable only by trusted accounts.
  Run the installer as the same account as submission.
- `JULIM_TLS_HOSTNAME` is the hostname clients use.
- `JULIM_TLS_TRUST_FILE` is a PEM bundle of trusted roots for the issuer. Keep it
  under operator control. Changing it requires a listener restart.

Set `JULIM_TLS_CERT_FILE` and `JULIM_TLS_KEY_FILE` to the issuer's complete
certificate chain and unencrypted key for each invocation of
`julim-server certificate-install`. Run the first installation before starting
`julim-server submission`. Subsequent installations publish a new generation
atomically. The listener checks for changes once per second. Existing sessions
finish with their original configuration.

A failed validation leaves the previous generation active. The listener logs a
generic rejection if it cannot load the published generation, retains the last
valid configuration in memory and refuses new handshakes when that certificate
expires. If the active generation is damaged on disk, reinstall a known-good,
still-valid pair before restarting. Keep protected backups of the chain and key
and remove retired generation directories under the same access controls after
confirming the replacement is active. The installer syncs directories on Unix.
The checked-in Compose profile still uses manual certificate files.

### Operator status and expiry alerts

Run `julim-server certificate-status` as the service account with
`JULIM_TLS_GENERATIONS` set. It reads a bounded, private `status.json` observation
written atomically by the managed listener once per second. Run only one listener
per generation directory. No status is published by the manual-file listener.
The command needs no certificate/key input variables or database credentials.

JSON output contains the loaded `generation`, leaf certificate `expires_at`,
`last_successful_reload` (initial load or adoption of a different generation),
`checked_at`, `tls_valid`, `reload_error` (null or `reload-rejected`), and `state`.
Times are Unix seconds. The loaded generation can differ from the manifest after
a rejected renewal. Leaf expiry is obtained from Rustls validation; `tls_valid`
also checks the chain at the observation time. This is a local observation, not
proof of network reachability or provider acceptance.

Exit status is zero only for `ready`. Monitoring should alert on any nonzero exit:
`expiring` means leaf expiry is within 30 days, `expired` means past leaf expiry,
`invalid-certificate` means the loaded chain cannot currently validate, and
`reload-rejected` means renewal failed while the previous configuration remains
loaded. `stale` means the observation is over five seconds old or ahead of the
local clock. Missing, malformed, oversized or inaccessible status also fails with
a generic error and no JSON. A stopped listener can appear fresh for five seconds;
combine this check with process supervision. Arrange a supervised timer or your
monitoring system to run this command at least daily and route failures to an
operator; Julim does not send alerts itself. Compare clocks when investigating
stale observations. Status write failures are logged generically on transition;
the old snapshot becomes stale if writes cannot recover.

Keep the status file private, like the generation directory; do not serve it via
public health routes. Status excludes keys, filesystem paths, hostnames and
issuer credentials. On restart the listener replaces the previous observation.
It does not consume the status file to select a certificate. After a reload
failure, reinstall a valid pair and confirm `ready` with the replacement generation.
ACME client selection, scheduled issuance and a disposable staging renewal drill
remain future work; these local checks do not complete automatic renewal.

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
