# SMTP relay delivery

This opt-in stage 3 increment dispatches submitted external mail through one operator-configured **implicit TLS** SMTP relay. The relay handles Internet routing, DNS authentication and downstream delivery. Standalone workers support [managed DKIM rotation](dkim.md#managed-selectors-on-a-standalone-host). Independent-provider acceptance remains open. Ordinary startup does not start a delivery worker.

[Optional DKIM signing](dkim.md) adds sender-aligned signatures and DNS record output using an operator-supplied key. Use the documented `dkim-check` command to verify DNS publication. Select the `outbound-dkim` profile to enable signing.

## Inspect a recipient domain's MX records

Run the server binary with an explicit trusted DNS resolver and the recipient domain to inspect its advertised mail exchangers.

```bash
JUSTOBOX_DNS_SERVER=192.0.2.53:53 justobox-server mx-check example.org
```

Replace the example resolver address with your resolver. The report orders explicit MX records on the queried name by preference. For a DNS alias, run the check again with its target name. A null MX reports that the domain refuses mail. Other root exchange configurations are reported as malformed.

## Direct delivery pilot

The `outbound-direct` Compose profile takes queued messages directly to a recipient domain's explicitly published mail exchanger on TCP port 25. It uses the same account token and queue as the relay worker. Run one outbound profile per sender so the selected transport is predictable.

Set `JUSTOBOX_OUTBOUND_SENDER` to the account address and `JUSTOBOX_OUTBOUND_TOKEN_FILE` to that account's private token file. Set `JUSTOBOX_DIRECT_HOSTNAME` to the sending machine's fully qualified hostname, `JUSTOBOX_DNS_SERVER` to a trusted recursive resolver's IP and port, and `JUSTOBOX_DIRECT_CA_FILE` to a readable PEM trust bundle. Configure `JUSTOBOX_DKIM_SELECTOR` and `JUSTOBOX_DKIM_KEY_FILE` as described in [DKIM signing](dkim.md), and publish the sender domain's DNS records. Then run:

```bash
docker compose --profile outbound-direct up --build -d
```

This pilot chooses one publicly routable IPv4 address from the explicit MX records and requires verified STARTTLS before transmitting the envelope or message. A temporary rejection or unavailable connection keeps the recipient in the retry queue. DNS aliases, implicit MX fallback, IPv6, and retrying another MX when the chosen server is unreachable remain outside this pilot. Restrict TCP port 25 egress at the deployment boundary if the machine routes public IP addresses to private infrastructure.


### Send one test message without Compose

`send-direct` runs once from the host. It uses the same message formatting, outbound content checks, and optional DKIM signing as the queued path. It looks up the recipient MX and requires STARTTLS before sending. It requires no running database, account token, or outbound worker. It makes one delivery attempt and reports the result without writing to the queue or Sent.

Use it for test messages. It warns and proceeds over STARTTLS when the server certificate has an untrusted issuer or a hostname mismatch. In those cases the connection is encrypted but the receiving server's identity is unverified. It also warns and follows an MX hostname's DNS alias to a public IPv4 address. The queued worker requires a verified certificate and direct MX address records. See [SMTP STARTTLS](https://www.rfc-editor.org/rfc/rfc3207.html) and [MX record rules](https://www.rfc-editor.org/rfc/rfc2181.html#section-10.3).

```bash
printf '%s\n' 'Hello from Justobox.' | \
JUSTOBOX_OUTBOUND_SENDER=me@example.com \
JUSTOBOX_DIRECT_HOSTNAME=mail.example.com \
JUSTOBOX_DNS_SERVER=1.1.1.1:53 \
JUSTOBOX_DIRECT_CA_FILE=/etc/ssl/certs/ca-certificates.crt \
cargo run --locked --bin justobox-server -- \
  send-direct 'recipient@example.net' 'Justobox SMTP test'
```

Use your sender address, sending hostname, reachable resolver, host CA bundle, and current test recipient. Omit the body argument and pipe in UTF-8 text for a multiline body. To test DKIM, also set both signing variables described above. The host still needs outbound TCP port 25. SMTP 250 means the receiving server accepted the message. Check the receiver for delivery and authentication results.


## Configuration

Before upgrading to schema version 7, stop outbound workers during an idle period. Interrupting an in-flight attempt can leave accepted mail pending for a duplicate delivery. Start the rebuilt workers after the migration completes so their queue calls use the new database API.

Provision an [account bearer/submission token](authentication.md) for the exact sender address. Store the 64 ASCII token bytes in a private file without a newline. The worker rereads it before every attempt; token expiry, revocation or account suspension pauses dispatch without removing queued mail. Replace the file with a newly provisioned token to resume. Tokens still share API and submission authority; dedicated application-password scopes remain future work.

Configure a relay authorized to send for that address. The relay must support implicit TLS, normally port 465; STARTTLS and plaintext fallback are unsupported. The CA bundle must verify the relay certificate chain, and the certificate must match `JUSTOBOX_RELAY_NAME`. No verification bypass exists. Supply the actual CA bundle for your provider; never use the repository's public test keys.

```bash
export JUSTOBOX_OUTBOUND_SENDER=person@example.org
export JUSTOBOX_OUTBOUND_TOKEN_FILE=/private/person-token
export JUSTOBOX_RELAY_ADDRESS=smtp.provider.example:465
export JUSTOBOX_RELAY_NAME=smtp.provider.example
export JUSTOBOX_RELAY_CA_FILE=/private/relay-ca.pem
export JUSTOBOX_RELAY_USERNAME=provider-login
export JUSTOBOX_RELAY_PASSWORD_FILE=/private/relay-password
docker compose --profile outbound up --build -d
```

Secret files must be readable by container UID 10001; keep their host permissions private. Relay usernames and passwords must be supplied together. Passwords are bounded to 1024 UTF-8 bytes without control characters or a trailing newline. AUTH PLAIN is sent only inside verified TLS when the relay advertises support. The Compose example requires authentication; invoking the binary directly may omit both relay credential variables for a relay with an operator-configured IP authorization policy. The database runtime credential remains separate from the account token and relay password. No new dependencies or roles are added.

Each worker serves one account. For another account, run a separate configured worker. `outbound-once` attempts at most one due recipient and exits; `outbound` continues, polling every five seconds while idle or unavailable. Restart the worker to reload relay credentials and CA configuration. DNS resolution uses the host resolver before a locking transaction; its timeout is OS-controlled. A resolution error records a durable retry and cannot bypass local expiry. At most four resolved addresses are tried, with three-second TCP connection budgets and one absolute 30-second connection/TLS/SMTP budget.

## Browser submission

The composer accepts comma-separated addresses in To, Cc, and Bcc, with a shared recipient limit across the three fields. An address listed more than once receives one copy, with To taking precedence over Cc and Cc over Bcc. Recipients see only To and Cc in the message headers. The sender can see all roles in Sent, and resending to selected failed recipients preserves their roles.

The composer displays the 40-address limit when a send exceeds it. Local recipients count toward the limit. The composer also displays queue health for accounts with external sending enabled. Eligible accounts can queue up to 100 pending messages and 100 MiB of queued MIME. If the external queue has insufficient capacity, the whole browser send is rejected and the composer keeps the message so the sender can check Sent and retry. A missing or mismatched sender configuration permits local-only submission. After an external send has been accepted, an unavailable or misconfigured worker leaves it queued for recovery.

Reopening the composer checks current queue usage, the age of the oldest queued message, and the number of recipients waiting for another attempt. The activity indicator reflects a successfully committed poll by an account-authorized worker in the last two minutes. It measures worker activity even when the relay is temporarily unreachable, so use the recipient outcomes in Sent to check delivery progress. The status includes counts and elapsed time, with no addresses, message data, or credentials. If activity is missing, the operator can verify the worker's configuration and restart it with the original account's scoped token. Pending recipients keep their retry schedule; recipients already accepted by the relay are tracked separately.

In the inbox, select **Compose** to send plain-text mail. Compose can submit to an enabled local recipient. External submission requires `JUSTOBOX_OUTBOUND_SENDER` to match the signed-in sender. Run the outbound worker for that account to dispatch queued mail.

The browser retries unconfirmed submissions with the same `Idempotency-Key`. A successful send records the result for seven days, scoped to the sending account. Local delivery, enqueueing, and the idempotency record commit together. The composer rejects an unknown or disabled recipient at a hosted domain.

## Envelope and message policy

Submission still commits local copies and the external queue atomically. Dispatch uses the stored envelope and exact MIME bytes, with SMTP dot transparency. DKIM prepends a signature only to the relay copy, preserving stored bytes. The initial subset requires one bare `From: person@example.org` matching the sender; Only Subject may use folding. The relay rejects display names, duplicate From headers, and Sender, Resent-* and Bcc headers. Header bytes are bounded to 16 KiB. Invalid messages fail locally with numeric 550 evidence rather than being rewritten or relayed.

A recipient domain appearing in any provisioned account address is treated as hosted, even for suspended accounts. Queued recipients under those domains fail locally: a typo or disabled local destination must not become an outbound relay recipient. Aliases and explicit domain ownership/routing remain future work. Operators must not provision a shared provider domain as a locally hosted domain and expect this heuristic to route other addresses at that provider externally.

## Durable outcomes and recovery

New queue entries wait at least 10 seconds before their first external attempt. The browser offers Undo during this window and reports which deliveries stopped. The app records the request before replying, so a worker restart still honors it. Already delivered local copies and external handoffs remain. In Sent, select failed recipients to open a new composition and review it before sending. Pending recipients stay on their original retry schedule. An operator can cancel pending recipients using the same sender token:

```bash
docker compose run --rm --no-deps outbound outbound-cancel 123
```

For a signed worker, use `outbound-dkim` in place of `outbound` in the command.

The command reports cancellation immediately and refuses unavailable, terminal or other-account queue IDs. Cancellation and dispatch serialize on the account: an already-started attempt may finish before cancellation. Known delivered or failed recipients retain their evidence. A lost acknowledgement can mean the relay already accepted mail despite a locally pending state; cancellation cannot recall it. Cancellation releases the pending quota. Browser composition uses this queue. Browser queue management and visible Undo controls remain subsequent increments; this command is an operator recovery interface.

Recipient progress lives in `justobox.outbound_deliveries`, scoped to the queue's tenant and account. The Rust worker runs maintenance, recipient locking, SMTP, outcome recording and queue completion in one transaction using parameterized SQL. The database validates and locks the account and token before issuing a transaction-bound write grant for that account. Row policies require the grant for delivery progress, queue completion and cleanup. The shared runtime role cannot read or change the grant table. The worker locks the selected recipient and advances its attempt counter in Rust. An authorized database caller can write pending delivery outcomes within its account under the same row policies. Submission uses its existing INSERT policy. Natural token expiry during the transaction does not discard known relay acceptance; an expired token cannot authorize a new transaction. Operators can inspect status, attempts, next attempt and last numeric SMTP code through their existing database administration channel. Relay response text, addresses, MIME and credentials are not logged.

- Final SMTP 250 records `delivered`, meaning accepted by the relay, not read or delivered by the recipient's provider. The worker closes without waiting for QUIT, so a later disconnect cannot undo known acceptance.
- Recipient, envelope or DATA 5xx records `failed`. Other unexpected replies, 4xx, TLS/network errors and lost final acknowledgements remain `pending`. Relay setup/authentication failures retry rather than permanently failing mail.
- Retries start after one minute and double up to six hours. Mail expires after 48 hours; the attempt limit is 32. Restarting a worker preserves this schedule. No automatic bounce is generated; failures remain visible to the operator.
- A database transaction covers authorization, one SMTP attempt and its outcome. Competing workers and submissions serialize per account. Revocation and suspension wait for an already-started bounded attempt, then prevent the next one. A submission may return a temporary failure while this lock is held. Transaction and idle-in-transaction timeouts bound abandoned database locks.
- A crash, lost SMTP acknowledgement or database failure after remote acceptance can leave the recipient pending, so a retry **can deliver a duplicate**. There is no claim of exactly-once external delivery. Terminal recipients are skipped.
- Completing all recipients releases the pending-message/byte quota. Terminal queue bytes and evidence become eligible for cleanup after seven days when an authorized worker runs. Indexed cleanup removes at most ten terminal entries per poll. Pending mail is never purged by this cleanup.

The mailbox backup fixture still excludes the queue. Restore procedures must keep outbound workers stopped until an operator has reconciled restored pending mail with possible external effects. Do not treat relay delivery as completion of Internet deployment.

Protocol references: [SMTP](https://www.rfc-editor.org/rfc/rfc5321) and [implicit TLS submission](https://www.rfc-editor.org/rfc/rfc8314).

## Testing delivery locally

The default Compose stack can deliver between two enabled Justobox accounts on a reserved test domain such as `example.test`. This exercises Inbox, Compose, and Sent without external delivery. To exercise the outbound worker, run the isolated deployment test with the repository's Rust SMTP relay fixture:

```bash
cargo test --locked --test deployment outbound::successful_relay_delivery_preserves_dot_lines_and_is_not_sent_again -- --ignored --nocapture
```

The fixture captures the SMTP message over implicit TLS and verifies that the worker records delivery without sending the accepted message again.

## Verification

The first isolated CLI case failed before `outbound-once` was registered. The initial fixture run was blocked by Python executable discovery, then by Windows sockets inheriting nonblocking mode; those were harness failures, not behavioral red results. Later regression runs reproduced early dispatch before the send delay, omitted PLAIN when listed after LOGIN, acceptance of bare header newlines, a retry-counter overflow, and HTTP readiness without migration 6. Those cases passed after the corresponding changes.

The pre-review fixed-snapshot run passed all **18 initial outbound cases**:

```bash
cargo test --locked --test deployment outbound:: -- --ignored --test-threads=2
```

Coverage includes independent recipient outcomes, exact/dot-stuffed bytes, restart/backoff, lost acknowledgements, database connection loss after relay acceptance, competing workers, expiry/attempt limits, hosted routing, From/Bcc policy, account/token isolation and revocation, TLS hostname verification, AUTH, send delay/cancellation, migration repair, quota release and terminal cleanup. Five of six existing submission cases passed in the concurrent run; the outage case timed out reading its SMTP reply. Its subsequent isolated rerun passed. Ordinary Rust checks passed 17 HTTP, seven MIME, four submission and five fixture cases; database/Compose cases remain explicitly ignored in that ordinary command. All-target Clippy with warnings denied, formatting, Compose configuration, 18 Python automation checks (one Unix-only check skipped on Windows), Ruff, the unchanged 145-crate license review and diff whitespace checks passed.

Security/simplicity skills were unavailable. Direct self-review checked scoped authorization, SMTP framing and deadlines, credential/log handling, retry/crash semantics, retention, and reuse of existing Rust TLS/token/database infrastructure. Review reproduced unauthorized completion with forged scope, retries/expiry bypassed by DNS errors, and unbounded cleanup. The four focused post-fix cases passed, covering those findings plus preservation of known acceptance when a token expires during its authorized transaction. The invalid Linux Compose flag was reproduced with the installed CLI, then replaced by a conditional test override whose combined Compose host mapping was validated. The Linux deployment suite itself was not run on this Windows host. The final fixed-snapshot rerun passed all **22 outbound deployment cases**, with zero failures, after these review fixes. Ordinary Rust checks, all-target Clippy with warnings denied, formatting and whitespace validation also passed on the final implementation. Independent code and security re-reviews are closed with no unresolved actionable findings. Both checked the completion proof, expiry behavior and bounded cleanup; code review also checked DNS retry handling and the Linux Compose correction. No real relay/provider delivery or production readiness is claimed. The ordinary and affected suites above were run; the repository's entire ignored deployment suite, including unrelated browser UI scenarios, was not rerun for this increment.
