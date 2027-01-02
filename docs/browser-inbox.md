# Password login and local browser inbox

This increment implements local username/password sign-in, persistent browser sessions, a read-only Alpine.js inbox, attachment downloads, live resync hints, and account-scoped device/session and authentication-event views. The final verification and review record below distinguishes full and affected reruns.

## Authentication architecture: passwords now, SSO and 2FA later

Account identity, authentication checks, and browser sessions are distinct. `auth_identities` binds a login identity explicitly to a tenant/account; `password_credentials` contains its password material. Password verification must succeed before session issuance. Sessions reference the identity and its current authorization version. They do not contain passwords or bearer tokens. Existing operator-issued bearer API credentials retain their separate contract.

SSO will add provider verification and an explicit provider/subject-to-account binding; matching email addresses alone must never link accounts. Provider provisioning, deprovisioning, replay protection, outage recovery, and operator recovery remain that increment's work. Do not manufacture a password or bearer credential for an SSO identity. The current schema accepts password identities only; a future migration must explicitly introduce supported provider identities.

Two-factor authentication is also future work. When an account requires it, password or SSO success must create only a bounded, short-lived, single-use pending challenge. A pending challenge grants no account, JMAP, body, download, session-management, or WebSocket access. Issue the full session only after every required factor passes. Enrollment, recovery codes, factor removal, replay and attempt limits, and recent-authentication requirements for sensitive changes must be designed and tested in that increment. Existing sessions must be invalidated or stepped up when authentication policy becomes stricter. Neither SSO nor 2FA is implemented or advertised as supported by this increment.

## Local provisioning and recovery

On an empty database, the server's migration command prints a one-time administrator setup link (`docker compose logs migrate` with Compose). Use it to create the first mailbox account and password identity, then sign in with the email shown on the setup page. Keep the link and logs private. The link expires after 30 minutes and requires HTTPS or a loopback HTTP origin. While setup is incomplete, `docker compose run --rm --no-deps migrate setup-link` prints a fresh link and invalidates the previous one. For a native deployment, run `justobox-server setup-link` with the migrator's database settings and the same `JUSTOBOX_BROWSER_ORIGIN` as its HTTP listener. Ansible omits the link from its deployment output. Setup closes permanently after registration; afterwards `setup-link` reports that it is closed and names the administrator email (email addresses only, never password material). If the administrator password is lost, `docker compose run --rm --no-deps migrate setup-link --reset` (or `justobox-server setup-link --reset`) prints the administrator email and a reset link that expires in 30 minutes. Redeeming it submits the administrator email with a new password; a mistyped address is rejected without consuming the link, issuing a new reset link replaces any outstanding link, the link is usable once, data is preserved, and every previous session stops with the old password. Issuing a reset link needs the migrator's database credentials, so keep them private. It is the recommended recovery path: faster and safer than editing password hashes directly. Instances whose administrator was provisioned without a password identity cannot use it; recover those by replacing the password hash as described below. The inbox currently provides mailbox access and device controls. Instance administration is performed through operator tools.

Future tenant invitations can use the same pattern for emailed and manually shared links. Limit issuance to tenant admins, bind the token to the tenant, recipient, and role, store only its hash and expiration, and consume it in the same transaction that creates access. Keep the token in the URL fragment and submit it in the request body.

The instance administrator can open **Devices and sign-ins ? Manage accounts**, enter a mailbox address, and copy a one-time invite link. The invite is valid for 24 hours and fixes the new account?s email address. Creating a new invite for the same address replaces the previous link. The recipient chooses a password and gets a regular account in the administrator?s tenant. Operators can also provision accounts and password identities directly. Usernames are exact, case-sensitive ASCII strings of 1–254 bytes; using the account's full email address avoids ambiguous names across organizations. There is no public signup or default password. For the instance administrator, the supported recovery path is `setup-link --reset` above. Other identities have no reset endpoint; operators recover access by replacing the password hash, which invalidates all sessions for that identity. Keep operator access and database backups protected.

The `password-hash` command reads 12–1024 password bytes from standard input and prints a salted Argon2id PHC string. Supply exact bytes without an added newline; never pass passwords in process arguments or SQL. For example, from Bash:

```bash
# Read privately; keep shell tracing disabled. The hash also needs protection.
read -rs -p 'New password: ' password
printf '\n'
printf '%s' "$password" | docker compose run --rm -T --no-deps app password-hash
unset password

docker compose exec db psql -U justobox_bootstrap -d justobox -v ON_ERROR_STOP=1
```

In that administrator SQL session, substitute the intended existing tenant/account, username, and printed PHC hash. Use SQL literals with proper escaping:

```sql
BEGIN;
INSERT INTO justobox.auth_identities (tenant_id, account_id, method, subject)
VALUES (1, 1, 'password', 'one@example.test') RETURNING id;
-- Use the returned identity id:
INSERT INTO justobox.password_credentials (identity_id, password_hash)
VALUES (1, 'PHC_HASH_FROM_ABOVE');
COMMIT;
```

Rotate by updating `password_credentials.password_hash`; its trigger increments identity version. Disabling/re-enabling an identity, changing its binding, or suspending/re-enabling an account likewise invalidates earlier sessions. Account suspension does not invalidate bearer credentials permanently: their existing active-account verification behavior is unchanged.

## Session and browser request contract

Open `http://127.0.0.1:8080/`. Set `JUSTOBOX_BROWSER_ORIGIN` to the exact browser origin when changing host or port. It defaults to that loopback URL. No HTTP or SMTP TLS is provided; retain the host loopback binding. This development profile must not be exposed to an untrusted network. Future Internet deployment must provide TLS before passwords or session cookies traverse an untrusted network.

`POST /session` requires a 32-character lowercase hexadecimal `Idempotency-Key`. Retry a sign-in whose response was lost with the same key, with one request in flight per key. After verifying the password, the server replaces the session for that identity and key and sends a fresh cookie. Start a new sign-in attempt with a fresh key. Apply schema version 12 and replace the app together during an upgrade so the running app and database use the same sign-in contract.

`POST /session` accepts JSON `{ "username": "…", "password": "…" }` within a 4 KiB body limit. The server verifies Argon2id v19 with 19 MiB memory, two iterations, and one lane. Only this provisioning profile is accepted, so a stored hash cannot increase verification costs. Unknown identities use dummy verification; wrong, unknown, suspended, and disabled logins fail generically. A database-backed global budget allows 60 attempts per five-minute window and returns 429 thereafter. Four HTTP workers bound concurrent hashing. This simple local throttle can be exhausted by another local caller; distributed abuse controls remain necessary before hosted use.

Success creates a new random 256-bit session and stores only its SHA-256 hash. The host-only `justobox_session` cookie uses `HttpOnly; SameSite=Strict; Path=/` and a 180-day Max-Age. It gains `Secure` when the configured origin is HTTPS; that configuration alone does not enable TLS. Sessions expire after 30 days without authorized activity or after 180 days absolutely, whichever comes first. There is no silent renewal beyond the absolute expiry. Last activity is updated at most once a minute, including live-socket verification while a tab is open. Expired/invalidated rows are pruned for the identity on issuance. At most eight sessions per identity may remain active; issuance serializes that capacity check.

Each authorized request checks session expiry, identity version and enabled state, and current account activity in PostgreSQL. No identity cache grants access during database outages. Requests already authorized before a concurrent change may finish. Cookie-authenticated JMAP and the existing content endpoints derive scope from this same identity. Ambiguous bearer/cookie combinations, duplicate session cookies, and duplicate HTTP headers are rejected.

Session creation, logout, session revocation, cookie-authenticated JMAP POSTs, compose, browser folder moves, and socket upgrades require the configured, non-null Origin. For a loopback origin, `localhost` and loopback IP addresses are equivalent on the same scheme and port. JSON POSTs require `application/json`; no CORS grants are supplied. Origin is never inferred from Host or forwarded headers. Session/authentication responses and private content use `no-store`. Cookies and passwords never appear in URLs, application logs, local storage, or session storage.

## Devices, IP addresses, and authentication history

`GET /sessions` lists active sessions owned by the current account, including which is current, browser label, observed login IP, creation/last-activity times, expiry, and authentication method. The browser label is a bounded User-Agent claim, not a trusted device fingerprint. IP is the accepted socket's peer; Docker may report its gateway. Caller-supplied forwarding headers are ignored. A trusted-proxy policy must be introduced explicitly before recording forwarded client addresses. This increment records login/revocation IPs, not every network address a roaming device subsequently uses.

`GET /auth/events` returns the account's latest 50 retained authentication events. Record successful and failed logins, logout, and session revocation in PostgreSQL; unknown-user failures have no account binding and remain operator-only. Throttled attempts are counted by the fixed login-budget row rather than unbounded events. Events contain time, identity, action, reported browser, and observed peer IP; never passwords, session cookies, bearer credentials, message content, or reusable secrets. On event insertion, prune events older than 90 days and cap the global history at 10,000 rows. This is bounded local authentication history, not a permanent compliance audit or an IP-based authorization rule. An idle instance may retain old rows until the next event; the API hides expired history.

`POST /sessions/revoke` accepts `{ "id": "session-id" }` and checks current account ownership inside the database. Another account's known identifier grants no revocation privilege. `POST /session/logout` revokes the current session and expires its cookie; retries clear an already invalid cookie too. These security actions have no confirmation modal and cannot be undone by restoring credentials. If logout cannot reach the server, the UI clears displayed mail and explicitly requires retry; it must not claim that the remote session was revoked.

## Inbox safety and live updates

The browser uses the locally served Alpine CSP bundle. It renders email text and attachment names with text-node bindings and keeps remote mail content disabled. `GET /api/v1/mail/messages` lists the account's Inbox in pages of 25, with previous/next controls. Body reads and forced binary downloads retain the [content API's](mime.md) limits, including its 1 MiB extraction ceiling.

Inbox, Sent, Archive, Spam, and custom folders have stable addresses under `/mail`. A bookmark at `/mail/message/<id>` follows the copy across folders. Enter a name in the folder pane to create a folder. To delete a custom folder, first move its messages elsewhere. The status line shows the selection count and offers Undo after deleting a folder or moving messages. Ctrl+Z or Command+Z reverses the latest of those actions in the current tab.

Use **Move to folder** for the open message or check several messages and use **Move selected**. The batch moves as one operation. **Undo move**, Ctrl+Z, or Command+Z restores the most recent move in the current tab, including all messages in a batch. If a message has since moved again, refresh the folder before trying another action. Keyboard undo inside editable fields keeps its normal typing behavior.

Opening a message marks it read. Use **Mark unread** or **Mark read** to change the saved status. **Mark spam** moves a message to Spam, and **Not spam** restores it to its original Inbox or Sent folder. These actions change browser placement. The inbound spam scanner, JMAP, and POP retain their existing behavior.

**Show original** previews the first 256 KiB of stored RFC 5322 source, including headers and MIME content, as plain text. Bytes outside UTF-8 appear as replacement characters in the preview. Use **Download original** for the complete message bytes. Moving a Sent copy preserves its delivery history and retention period. Move the copy back to Sent to view delivery outcomes or retry failed recipients.

The UI clears private state on authentication failure and protects asynchronous responses with account/selection generations so late results cannot restore mail after logout or account switching. Account changes cancel outstanding fetches; refresh flags and post-await work belong to their generation. Reconnect waits for the current identity before opening another socket. Sign-out retries are disabled while a logout request is in flight. Service failures are reported inline. Controls are labelled, keyboard accessible, and have visible focus and an announced status.

`GET /events` upgrades an authorized session with a matching Origin. Its only product message is a content-free `resync` hint. The browser refreshes its authorized Inbox from the [versioned inbox API](inbox-api.md) after connect, reconnect, and resync hints. Retry uses bounded backoff with jitter. Count-based, account-scoped polling detects newly received mail, including a late commit with an earlier allocated sequence ID. Folder moves are reflected when opening or reloading a message and when refreshing its folder.

Eight socket workers allow at most eight reservations globally and two per account, separate from the four HTTP workers. Incoming messages/frames are limited to 1 KiB, output buffering to 4 KiB, reads to 100 ms, and writes to 500 ms. An absolute 100 ms transport deadline and at most 64 bounded reads per protocol call also prevent unfinished messages from postponing revalidation indefinitely. The protocol library enforces masking/control-frame rules. Four verification workers and a bounded four-slot queue perform database checks; a four-second caller deadline disconnects sockets independently of a stalled database transport. There are no replacement threads for stalled verification. Revalidate before hints and about every two seconds; verify the required ten-second disconnect bound for revocation, logout, suspension, expiry, and database failure under saturation. Invalid/overloaded upgrades currently return a generic failure when verification cannot establish an authorized live state. Sockets do not carry mail content.

## TypeScript sources and runtime validation

First-party browser code is TypeScript. `crates/server/web/inbox.ts` and `setup.ts` are strictly type-checked without Node typings, including `noUncheckedIndexedAccess` and unused-code checks. The web export compiles the browser scripts into the published assets. The Playwright runner source is `tests/ui/inbox.mts`, compiled to the committed `inbox.mjs` the Rust fixture starts directly.

The `InboxState` interface uses `ThisType` for Alpine's per-instance data factory. The browser validates account identity, folder pages and placement, message bodies and attachments, session and authentication-event listings, setup responses, and the literal `resync` WebSocket hint before applying them to UI state. Invalid payloads produce inline errors. Invalid account identities leave the browser at sign-in.

## Backup, runtime privilege, and verification boundaries

Runtime table access to password material, sessions, audit history, and rate state is denied. Restricted migration-owned functions have fixed `pg_catalog` search paths and no public execution grants. Password verification needs one matching hash returned by a function; runtime code and the shared SMTP role are trusted with that capability. Split process privileges before treating SMTP compromise as isolated from browser authentication. Diagnostic/database parameter logging must redact passwords and credentials. Operators and database administrators remain trusted.

Scoped mailbox backups exclude passwords, identities, sessions, and audit IP history. An empty-instance mail restore must provision new authentication and verify scoped body/download reads. Whole-instance recovery must invalidate recovered sessions or preserve later revocations before serving traffic.

Application/protocol cases and disposable Compose ownership remain Rust. Playwright is explicitly requested for headless UI acceptance; its small UI runner uses Rust-provisioned accounts and requests SMTP delivery from its Rust fixture. No application assertions or protocol fixture migration to Python is introduced. Install the locked test tool with `npm ci --ignore-scripts --omit=optional` in `tests/ui`, then `npx playwright install chromium`, and check/build the TypeScript sources with `npm run typecheck` and `npm run build`. Run `cargo test --locked --test deployment -- --ignored --test-threads=2` for isolated deployment acceptance, including the Playwright case. Browser tooling is host-only and is not added to the production image.

## Verification and review closure

Acceptance is closed across the full backend run and affected browser rerun:

- The last complete native deployment run executed 85 cases: all 84 non-UI cases passed, including SMTP crash/lost-reply behavior, scoped reads, database restart, socket limits/deadlines and independent empty-instance restoration. Its browser case exposed the delayed previous-account query described below.
- After that browser-only correction, the complete extended Playwright case passed against the final UI. It verifies login/rejection, keyboard focus, persistence, exact downloads, inert mail text, live resynchronization, device revocation, delayed identity verification, overlapping sign-out prevention, held old-account queries, and late body responses. No Rust API/storage/SMTP runtime code changed after the full run. The 85-case command was not repeated after this final UI fix; the affected browser case was rerun instead.
- `cargo test --locked` passes all 29 active local checks: 17 HTTP cases, four readiness-fixture cases, one injected-disconnection fixture case, and seven MIME cases. The ten existing database storage checks also pass inside the deployment recovery fixtures.
- Formatting, all-target Clippy with warnings denied, Ruff checks/formatting, and the 123-crate license gate pass. Python's 17 automation cases pass with one Unix-permissions case skipped on Windows.

The main affected command is:

```bash
cargo test --locked --test deployment browser::when_using_the_browser -- --ignored --test-threads=1
```

## TypeScript migration evidence

The migration's new public-boundary regression is the `malformed server data` Playwright scenario. Its red run routed `/jmap` to an object where the identifier list belongs and waited for the inline recoverable error: against the previous untyped inbox the status stayed clear, the malformed object reached message-list state, and the scenario failed by timeout before reaching the message-body case. After typed runtime validation, the same scenario passes: the inbox query and message body are rejected with the documented inline errors, the message pane stays empty, and normal serving resumes after the interception is removed. Review extended the scenario to four rejection paths: a malformed session list shows the sessions error, and a malformed identity response on reload leaves the sign-in view instead of a half-signed-in state. The runner deadline rose from two to three minutes for the longer scenario list.

- The full extended Playwright case passed after the correction: all eight scenarios, including the new malformed-payload rejection, run against the TypeScript assets served by the Rust server from the published web folder.
- `npm run typecheck` and `npm run build` in `tests/ui` pass for both strict configurations: the browser sources compile without Node typings and the Node runner compiles against them. The deployed scripts are compiled fresh into the published web folder by `scripts/export-web.mjs`; the directly invoked runners keep their committed compiled output, and `scripts/check-web-typescript.sh` fails when that output no longer matches its sources; its drift failure was exercised by corrupting a compiled file before rerunning it green, and it is now part of `scripts/check-linux.sh`.
- `cargo test --locked` passes all active local checks, formatting and all-target Clippy with warnings denied pass, and the 205-crate license gate is unchanged because no Rust dependency was added. The two npm dev-dependency additions (TypeScript 5.9.3, @types/node 24.19.4) are recorded in [licensing](licenses.md) as host-only tools.
- A full local run first failed for environment reasons: the host disk filled during verification, producing transient compiler crashes and link errors unrelated to the change. After removing only regenerable test artifacts (accumulated `*-test-*` Compose images, build cache, and previous sessions' worktree build directories), every check above passed without source changes.
- The 126-case deployment suite was not rerun in full for this increment; the affected browser case and the local suites cover the changed behavior, and no Rust runtime code changed.

TDD first reproduced the missing inbox/Origin/cookie boundary through HTTP and an unauthorized socket route. Later public regressions reproduced audit history moving to another account when an identity was rebound, missing-schema readiness returning 200, continuously unfinished socket input delaying revocation beyond ten seconds, and two-tab identity changes retaining private state. Audit events now freeze their owner/method, readiness checks schema 4, and protocol reads have independent absolute deadlines and work budgets.

Playwright additionally reproduced a reconnect starting before a delayed identity check and two overlapping logout requests. Their ordering/serialization fixes passed the extended UI flow. A held previous-account inbox response then made an intermittent empty-list failure deterministic: the old refresh's busy flag blocked the new account. Cancellation and generation-owned refresh finalization now let the new inbox populate before the held response is released, without restoring old content. The test always completes its Playwright routes, even for canceled browser requests, so route cleanup cannot hang the acceptance runner.

Two existing fixture gaps surfaced during broad runs. A one-second readiness probe discarded a valid delayed 503 within the service's database budgets; a local HTTP-boundary regression failed with 0 instead of 503 before increasing the probe's socket budget to five seconds. The real database outage/recovery case passed afterward. A Windows TCP reset during deliberately lost SMTP replies previously panicked the test driver. Only that injected-disconnect reader now accepts a reset as no confirmation; normal SMTP reads remain strict, the relay still independently requires upstream 250, and retry still proves two stored copies. Its real TCP-reset regression and deployment case passed.

Security and simplicity skills were unavailable, so direct reviews covered authorization, credentials, bounded resources, recovery, duplicated state and unnecessary services. Separate independent static code and security reviewers then reviewed the implementation and focused corrections. All actionable findings above are resolved; the final request-generation review reports no remaining code or privacy findings. A separate fixture reviewer also found no issues and independently ran its reset regression. Reviewers' static conclusions are distinct from the primary implementer's executed test evidence.

### Sent mail

Open **Sent** to read copies of messages accepted through the browser composer in the last 30 days. Select a subject to read the body. **Refresh Sent** checks for newer delivery outcomes. Recipients can show queued or retrying, relay acceptance, failure or expiry, or cancellation. Relay acceptance means the relay took responsibility for delivery. It does not confirm arrival in the recipient's mailbox.

Browser retries return the original send ID during the seven-day idempotency window. Existing accepted requests from before Sent was introduced can still be replayed and have no send ID. The sender copy and its outcomes remain available after the relay queue removes its terminal entries. Sent copies expire from the view after 30 days. Sends and relay runs remove expired copies in bounded batches for the account.
