# Justobox implementation plan

Build a self-hosted Rust mail, calendar, and drive suite in one repository. Use the same product artifacts for our hosted service. Implement the application servers ourselves. Use PostgreSQL for transactional storage and reviewed libraries for cryptography, TLS, database access, and parsing.

## 1.0.0 milestone — March 1, 2027

Release 1.0.0 as the backward-compatibility baseline for Justobox. Prioritize stabilizing what ships and proving that installations can upgrade safely. The delivery sequence below tracks broader product work; unfinished features can ship after 1.0.0.

- [ ] Document the supported APIs and protocol behavior, persisted data fields, and upgrade starting versions for 1.0.0.
- [ ] Verify a clean install and upgrades from each supported starting version. Check that existing client requests still work and that stored data remains intact and readable after migration.
- [ ] Resolve compatibility issues in the release candidate and document the supported upgrade path before publishing 1.0.0.
- [ ] **Load and recovery testing.** Define a representative small-organization deployment and measurable targets. Exercise normal, peak, and sustained overload with populated accounts and concurrent mail, calendar, file, and MCP traffic. Record throughput, latency, errors, resource use, and queue drain time. Verify that accepted writes survive and that the deployment recovers after traffic subsides or storage fails. Publish the tested workload and limits.
- [ ] **Restore and operator readiness.** Rehearse a fresh install and restoration of a populated backup. Verify client resynchronization, stored content, and permissions. Document recovery steps for unavailable storage and a full disk.
- [ ] **Data portability and protection.** Define export scope for personal and organization data, ownership on account removal, and the trash and purge lifecycle. Document the release's at-rest protection for live data and backups. If application-level encryption ships later, plan a resumable upgrade that preserves fields and identifiers and keeps existing data readable, with documented key ownership and recovery.

### Required before 1.0.0

Start client protocol work with permission-scoped app passwords for mail. Use them for IMAP over TLS in an isolated deployment and verify mailbox behavior across restarts. WebDAV and CalDAV reuse app passwords when their storage is ready.

- [ ] **Basic client protocols.** Ship IMAP for mail, WebDAV for file storage, and CalDAV for calendars. Verify that existing clients can read and update authorized data and that changes persist across restarts. See [client protocol access](#client-protocol-access).
- [ ] **MCP support.** Ship the initial permission-scoped MCP tools for mail and files. See [API and MCP access keys](#api-and-mcp-access-keys).
- [ ] **Permission-scoped credentials.** Support multiple app passwords and API keys per account, with independently assigned permissions. Removing one immediately disables it and moves it to trash. An authorized user can restore it within the recovery window using Undo (Ctrl+Z / Cmd+Z), subject to current account status and permissions.
- [ ] **Basic organization management.** Let authorized organization administrators add, suspend, and remove accounts. Removal disables access immediately and moves the account to trash. Undo (Ctrl+Z / Cmd+Z) restores the account within the recovery window. Suspension can be reversed by an authorized administrator. Restoring an account preserves any prior suspension and requires explicit reactivation of disabled credentials. Revoked sessions stay revoked.
- [ ] **Files, attachments, and basic storage.** Support storing, listing, uploading, and downloading files and sending and retrieving mail attachments. Verify that content survives restart, access is scoped to the authorized account or organization, and interrupted uploads leave no visible partial files.

## After 1.0.0

Extend shipped features through backward-compatible additions. Keep existing APIs available and preserve their request and response contracts and behavior for existing clients. Keep existing persisted data fields and their meaning across upgrades. Add fields in ways that let existing clients and stored records continue to work without changes.

- [ ] **Guided DKIM setup.** Show clear DNS records, verify publication, and guide operators through key rotation. Verify setup and rotation failure recovery on a fresh self-hosted deployment.
- [ ] **Simple TLS certificate setup and automatic renewal.** Show certificate status and actionable failure messages. Verify issuance, renewal, and failure recovery on a fresh self-hosted deployment.
- [ ] **Message labels.** Add labels to messages while preserving existing folder behavior, message APIs, and stored fields.
- [ ] **Better UX.** Improve existing mail, calendar, file, and administration workflows, including first-run guidance and recovery feedback.
- [ ] **Personal and organization password management and two-factor authentication.** Extend the existing sign-in and credential flows for personal accounts and organization-managed accounts.
- [ ] **Full-text search.** Build a rebuildable index over existing content. Enforce current access permissions and exclude deleted content. Define how indexing works with encrypted deployments.
- [ ] **Sieve filters.** Add optional delivery rules while preserving default delivery behavior. Define their ordering relative to spam classification, quotas, and delivery retries.
- [ ] **Performance improvements.** Use the release benchmark to prioritize improvements that preserve API behavior and stored data.

## Target customers and product priorities

Target retail customers (individuals) and small and medium-sized businesses with fewer than 50 people. Support both hosted SaaS and self-hosting for these customers. This is our initial market focus, not a technical account limit.

Serve active self-hosting users first. The self-hosted product is the primary deliverable, and hosted operation stays last in the delivery sequence. Self-hosters bring their own clients, so Justobox does not ship first-party mail or calendar phone apps. It serves existing clients through standard protocols instead; see [client protocol access](#client-protocol-access).

Our goal is to make installation and ongoing operation simple for a small organization without dedicated mail expertise. [Optional DKIM signing](dkim.md) provides operator-supplied keys, DNS record output, a DNS publication check, and standalone managed rotation. The [TLS submission listener](submission.md) supports manual certificate setup and [managed installation and reload](submission.md#managed-certificates). The [ACME runbook](acme-renewal.md) documents scheduled issuance, with external staging verification pending. The private operator status command reports loaded generations, reload failures, and expiry warnings. An external monitoring schedule must route its nonzero exit to an operator.

For paid offerings, price by GB of combined email and drive data, rather than by seat or user. Adding people should not itself increase the subscription price. Exact rates, billing period, storage measurement, and included usage remain to be defined; this does not introduce a per-GB fee for running the open-source software on a self-hoster's own infrastructure.

## Web architecture and interaction rules

- [ ] **Enforce ESLint for TypeScript and JavaScript.** The pinned toolchain checks first-party sources and skips vendored files and committed generated output. The repository pre-commit hook checks staged sources, and the same ESLint configuration runs across the tree on pushes and pull requests. Local verification with Node.js 24.12.0 confirmed that a staged TypeScript violation blocked a commit and that the full-tree command used by CI rejected the same violation. Both lint paths passed with clean input. Completion still requires a hosted workflow run that rejects a deliberate violation and one that passes on clean input. [Installation and commands](testing.md#eslint).

Use Alpine.js for the web interface and Rust for the backend. Add an authenticated WebSocket connection for live notifications of new email and product events, including calendar changes as that stage arrives. Treat push notifications as prompts to fetch current authorized state through the API; reconnect and resynchronize after missed or duplicate notifications. Bound connections and queued notifications, enforce tenant/account scope, and stop delivery when access is revoked. Review the exact Alpine.js version, its dependencies, and notices before adding web assets. The local [browser inbox](browser-inbox.md) implements these choices for read-only mail; calendar and other product events remain future increments.

- [x] **Migrate first-party JavaScript to TypeScript.** Convert the browser inbox and Playwright UI tests, and require strict type checking for all first-party frontend and JavaScript-toolchain sources. Type UI state, API payloads, and WebSocket events, and validate untrusted data at runtime. Use reviewed Alpine.js as a third-party browser dependency with typed integration. [Sources, validation, and evidence](browser-inbox.md#typescript-sources-and-runtime-validation). Compiled script output stays committed so the Rust build remains Node-free; the static-export item below will replace that with a build-time export.
- [x] **Export static frontend assets at build time.** Use Node.js for build, type checking, and UI tests. Export HTML, compiled browser JavaScript, and CSS before building the Rust server. Have Rust serve those assets and keep Node.js, npm, and build dependencies out of deployed packages and images. Verify that a clean build exports the assets and that the existing inbox UI tests pass against a deployed artifact running without Node.js. `scripts/export-web.mjs` (compiled from `scripts/export-web.mts`) publishes the folder with its `manifest.json`; the server loads that folder at startup (`JUSTOBOX_WEB_DIR`, defaulting to a `web` directory beside the binary) and refuses to start without it, naming the export command for recovery. The Docker build exports the folder in its build stage and deploys it at `/usr/share/justobox/web`; the release archive and the Ansible role place it beside the binary. The committed compiled browser scripts that the Node-free `include_str!` build needed are gone with the embedding itself; the export compiles them fresh, so `check-web-typescript.sh` now guards only the directly invoked runners. `scripts/test-export-web.sh` verifies the published folder, and a startup deployment case verifies the missing-folder failure message.

**Confirmation modal dialogs are forbidden in the product UX.** Make actions reversible and provide immediate feedback with an accessible Undo control. Support application undo with **Cmd+Z / Ctrl+Z** across state-changing actions, including email/draft creation, folder moves or drops, renaming, deletions, and account removal. Preserve native text-editing undo while focus is in an editor or input; provide the visible Undo control for application actions as well.

- [ ] Define undo scope, ordering, retention windows, and behavior across reloads, reconnects, multiple tabs, and concurrent edits before adding mutations.
- [ ] Implement server-backed reversal for committed changes, checking current authorization and object versions. Report conflicts inline without overwriting intervening changes or restoring another account's private data.
- [ ] Make folder/message deletion and account removal recoverable for a clearly stated period before permanent purge. Removing an account immediately disables access; undo must not silently reactivate old credentials or revoked sessions.
- [ ] Keep external effects cancellable before dispatch: for example, provide a visible send-delay window for undoing queued mail or invitations. Once delivered externally, do not claim that undo can recall them. Permanent purge is likewise irreversible; communicate deadlines and unavailable undo inline, without a confirmation modal. Never reconstruct bytes already permanently erased.

Validate undo for creation, rename, move/drop, deletion, and account removal, including keyboard and visible controls, expiry, retries, authorization changes, and concurrent edits. Check live updates after reconnect and revocation, and ensure that email HTML is never evaluated as Alpine.js templates or directives. Deliver these capabilities with the corresponding mail, calendar, drive, and account-management increments; they are not already implemented by the proposed event log.

## Mail UI improvements

- [ ] **Stable layout.** Remove transient progress rows that push content down. Keep the current message list and selection visible during background updates. Use existing controls or reserved space for necessary status and actionable errors. Check that controls and message content stay in place during a delayed refresh, a live update, and a send attempt.
- [x] **Stable mail URLs.** Start with `/mail`. Use `/mail/<folder>` for folder views and `/mail/message/<message-id>` as the canonical message URL, keyed by an immutable internal message ID. Resolve the current folder when opening the message. Verify that a saved link still opens the same message after a folder move, along with refresh, browser back and forward, and returning to the requested view after sign-in. Handle missing or inaccessible messages without exposing private data.
- [ ] **Password visibility and limit.** Put a keyboard-accessible eye toggle at the right edge of the password field on setup and sign-in, with an accessible name and a pressed state when the password is visible. Keep setup’s existing 1,024-byte maximum visible and add it to sign-in. Check the boundary with multibyte passwords so browser feedback agrees with server validation.
- [ ] **Devices and sign-ins.** Move session details, revocation controls, and recent authentication events to a dedicated authenticated page. Provide a stable URL, a clear way back to mail, and preserve the existing revocation behavior.
- [ ] **Composer actions.** Review the reported four-button cluster around Send at desktop and narrow widths. Keep Send primary, make Close secondary, and show retry and Undo only when applicable. Check that keyboard navigation and recovery after a failed or uncertain send still work.

### Planned browser routes

| URL | Page and navigation |
| --- | --- |
| `/` | Entry point. Send signed-in users to `/mail` and other users to `/sign-in`. |
| `/sign-in` | Sign in and find account-recovery help. After sign-in, return to the requested internal page or open `/mail`. |
| `/setup` | Create the administrator account using the one-time setup link. On success, offer **Continue to mail** and **Set up domain**. |
| `/reset-password` | Set a new administrator password using the one-time reset link. On success, offer **Sign in**. Keep previously issued reset links working until they expire. |
| `/setup/domain` | Administrator-only domain and DNS setup. Bookmarkable and available after first run. |
| `/mail` | Mail entry point. Open `/mail/inbox`. |
| `/mail/inbox`, `/mail/sent`, `/mail/archive` | Folder views under `/mail/<folder>`. Reserve `message` as a route segment when adding custom folders. |
| `/mail/message/<message-id>` | Open the message by its immutable internal ID and resolve its current folder. The same link works after a move. |
| `/settings/security` | Signed-in user's devices and recent sign-ins, with session revocation and a link back to mail. |
| `/settings/api-keys` | Signed-in user's REST API and MCP access keys: create, name, choose permissions, copy once, and revoke. Link back to the security page. |

Verify direct navigation, refresh, browser back and forward, and sign-in return for protected pages. Accept only known same-origin page paths as sign-in return targets and check access to the page and its data. Strip one-time credentials from the visible URL after reading the link and exclude them from return targets. Keep Compose within mail for now.

Inbox and Sent copies have immutable IDs in one browser namespace. Received copies use odd IDs and submitted copies use even IDs, derived from their existing storage keys. Archive and restore change browser folder membership. JMAP and POP continue to expose received mail through their existing interfaces. Archived Sent copies retain their retention period and delivery history. Restore a copy to Sent to inspect delivery outcomes or retry failed recipients.

## First-run domain setup

- [ ] **Give domain setup its own page.** After administrator creation, show that the account is ready and provide clear actions to continue to mail or open **Set up domain**. Plan a stable `/setup/domain` route that administrators can revisit after sign-in. Keep one-time setup and reset tokens out of that route.
- [ ] **Start from the configured TLS/ACME hostname.** Prefill the hostname from the deployment configuration used for the certificate. Show it as the service hostname and let the administrator confirm the mail domain and DNS zone separately when they differ, such as `mail.example.org` and `example.org`. When no hostname is configured, ask the administrator to enter it. The administrator’s email suffix plays no role in the default.
- [ ] **Make DNS setup actionable.** For the selected incoming gateway and outgoing relay, show applicable records with copyable type, name, value, and priority where relevant. Identify who supplies each value, show which checks are pending or failing, and give a next action for each failure. Keep the existing warning about preserving current MX records until the replacement gateway is ready. Verify a first run with a different administrator email domain, a reload of the domain page, and recovery from missing or incorrect DNS records.

## Where we are

**Stages 1 and 2 (local mailbox) are complete for local development.** Password sign-in, the read-only browser inbox, attachment downloads and live hints have [acceptance evidence](browser-inbox.md#verification-and-review-closure). The next release work is scoped app passwords and IMAP for the local mailbox. Stage 3 still tracks controlled Internet delivery with TLS, submission, and an outbound queue.

The delivery order is **foundation → local mailbox → Internet mail → calendar → drive → hosted operation**. Finish the local mailbox acceptance checks before moving on to Internet delivery. The detailed storage/recovery proposal below is future design, not a list of features already implemented.

## What is done

These are implemented increments; stage 2 completion evidence is recorded below. Evidence links describe checks recorded for each increment; they are not a claim that the suites were rerun for this plan edit.

- [x] **Docker/PostgreSQL foundation (stage 1).** Documented startup, separate database roles, migrations, readiness, outage recovery, and persistent data. [Evidence](foundation.md); local development only.
- [x] **Mailbox storage (part of stage 2).** Atomic recipient delivery, exact raw MIME bytes, tenant/account-scoped internal reads, and bounded pagination. [Evidence](mailbox.md); restore checks, but no public content API or production backup service.
- [x] **Local SMTP receiver (part of stage 2).** Active-recipient validation, bounded input, and durable commit before acceptance. [Evidence](smtp.md); crash and lost-reply checks. No TLS, sender authentication, or outbound delivery.
- [x] **Account authentication (part of stage 2).** Operator-issued hashed, expiring bearer credentials; `GET /account` verifies identity, revocation, and suspension. [Evidence](authentication.md); browser password sessions are a separate later boundary below. Bearer credentials still authorize the metadata/content API.

## Stage 2 completion and next milestone

Checked items below are complete with evidence. The next implementation stage is Internet mail in the delivery sequence; SSO and 2FA remain separate planned identity increments.

- [x] **Authenticated JMAP metadata reads.** The first partial subset supports `Mailbox/get`, `Email/query`, and metadata-only `Email/get`. Public checks cover authorized reads, bounded pagination, same/across-tenant identifier isolation, and failure without access during authentication/database outages. [Supported subset and evidence](jmap.md); MIME bodies and general JMAP client compatibility remain work. Application tests and fixtures now live in Rust ([coverage map](testing.md)). Independent code/security reviews and final affected regression checks passed.
- [x] **MIME bodies and attachment access.** Bounded local content endpoints read bodies and download decoded attachments from stored raw mail, enforcing current credential scope. HTML is converted to text and escaped; remote content stays disabled. Checks cover SMTP-to-body/download reads, malformed/oversized input, and same/across-tenant identifier isolation. [Contract, limits, and evidence](mime.md) describe the initial subset, including the 1 MiB extraction limit and rejected attached-message/digest types. Independent code/security reviews are closed.
- [x] **Browser login and minimal web inbox.** The selected [username/password and session architecture](browser-inbox.md) separates identity, verification, and session issuance for future SSO and 2FA. Persistent sessions include device/browser, peer-IP, last-activity and authentication-event history, with revocation controls. Alpine.js on Rust lists/reads messages and downloads attachments, with authenticated WebSocket hints. Checks cover suspension and revocation, safe reconnect/account switching, request cancellation, and inert email rendering. [Final verification and review closure](browser-inbox.md#verification-and-review-closure) distinguishes the full backend run from the final affected Playwright rerun.
- [x] **Stage 2 acceptance checks.** Combined native checks deliver an attachment, crash the committed stack, verify scoped authenticated body/download reads, restore onto an empty isolated instance, provision new authentication and repeat reads while denying other accounts/tenants. Existing pre-commit crash and lost-reply/retry cases also pass; the ten storage checks remain covered. [Evidence and limits](browser-inbox.md#verification-and-review-closure).

For each implementation increment, follow the repository's [$challenge-tdd-review](../.agents/skills/challenge-tdd-review/SKILL.md) workflow: failing public-boundary checks first, implementation, affected verification, and code and security review by one reviewer with findings resolved. Update this plan's status and evidence links when an increment is complete.

## Delivery sequence

- [x] **1. Dockerized foundation — Done.**

  Add a Compose environment from the first implementation commit, build the Rust service in Docker, and run PostgreSQL on a private network with a persistent volume. Separate bootstrap, migration, and runtime privileges. Supply credentials at deployment.

  **Complete when:** From a clean checkout, one documented command starts the stack. The Rust service uses its runtime role to read migrated state, reports unavailable while the database is down, and recovers when it returns. Data survives container replacement.

- [x] **2. Local mailbox — Done for local development.**

  Implement bounded inbound SMTP, recipient validation, durable message acceptance, tenant-scoped mailbox reads, an authenticated web inbox, and a JMAP Mail API. Initially keep message bytes and mailbox metadata in one PostgreSQL transaction.

  **Complete when:** Deliver a message with an attachment, crash around the commit boundary, and prove every acknowledged message remains readable. Verify another account cannot fetch the message or attachment by identifier. Restore a backup onto an empty instance and repeat the reads.

- [ ] **3. Internet mail — In progress.**

  The [TLS submission increment](submission.md) adds authenticated submission and durable external queueing. [Opt-in relay dispatch](outbound.md) adds certificate-verified TLS and per-recipient retry state; its verification and review closure are recorded separately. Direct MX delivery and controlled Internet-provider acceptance remain pending.

  [Optional DKIM signing](dkim.md) adds sender-aligned RSA-SHA256 relay signatures, public DNS record output, operator DNS publication verification (`dkim-check`) and rotation guidance. The bounded check detects missing, ambiguous, restricted and mismatched keys through an explicitly selected resolver. Standalone managed keys support prepared, active, and retired selectors. Fresh deployment and external verification remain open.

  Implement authenticated submission, an outbound queue, per-recipient retries and failure handling, and abuse limits. Configure TLS and monitor expiry, and verify DNS, SPF, DKIM and DMARC on a controlled domain. Verify provider support for outbound SMTP and reverse DNS. Guided setup and automatic renewal are post-1.0.0 work.

  Integrate Rspamd through its private HTTP worker. The initial inbound check runs after SMTP DATA and before the durable delivery acknowledgement. It records the scan result or an unchecked outcome after a bounded timeout. See [inline inbound spam checks](inbound-spam.md). Junk routing and an optional managed Rspamd deployment remain future work.

  Share the learned statistics across all domains on one installation, because a Bayesian classifier needs a few hundred examples before it helps and a single domain rarely has them. Allow per-domain thresholds later through Rspamd's settings. Record the score, action and matched rules for each message in PostgreSQL with its recipient domain, and build the administrator's spam statistics from those records per domain and per account, rather than from Rspamd's own history. When a user moves a message into or out of Junk in the browser, over IMAP or through JMAP, send it to Rspamd as a spam or non-spam example, and remember which messages were already sent so a repeated move does not send them twice. Tell self-hosters which blocklists the filter queries, because those queries send the sender's address and the domains in a message to outside services.

  **Complete when:** Exchange mail with independent providers, check authentication results, reject unauthorized relay, and show that queued deliveries survive a restart. Exercise a lost SMTP acknowledgement and document possible duplicate delivery. Show a spam decision on a message delivered through the filter.

- [ ] **4. Calendar — Not started.**

  Add event storage, time zones, recurrence exceptions, invitations, and web editing. Use the existing mail queue for invitations. Serve calendars and contacts to existing clients through JMAP Calendars and JMAP Contacts; see [client protocol access](#client-protocol-access).

  **Complete when:** Move one occurrence across a daylight-saving transition, accept it from a second account, and verify duplicate invitation delivery has one effect.

- [ ] **5. Drive — Not started.**

  Add authenticated uploads, version history, quotas, sharing, revocation, and a web file browser. Measure PostgreSQL backup and restore with representative file sizes before choosing a separate blob store. Serve the same files over WebDAV so existing sync and photo-backup apps can use them without a first-party phone app; see [client protocol access](#client-protocol-access).

  **Complete when:** Interrupt an upload, retry it, revoke a share, and restore a previous version. Verify quota consistency and access checks across tenants.

- [ ] **6. Hosted operation — Not started.**

  This stage is last. Release the self-hosted product before operating a hosted service.

  Package the tested self-host deployment and operate the same release for invited tenants. Add tenant provisioning, audit events, sender suspension, backup drills, and migration recovery.

  Replace [the singleton first-run setup table](../migrations/008_first_run_setup.sql) with tenant-scoped invitations. Bootstrap the root tenant's system administrator with a single-use invite link, then let authorized administrators invite people to their own tenants by email or by sharing a link or code. Bind each invite to its intended tenant and role, and track pending, accepted, expired, and revoked states. Resend a pending or expired invitation with a fresh credential and expiry, invalidate the previous credential, and retain issuance and acceptance history. Preserve the one-time bootstrap guarantee for existing deployments and keep administrator account recovery separate from invitation acceptance.

  **Complete when:** Restore one tenant without disturbing another, contain a compromised sender, and recover from a failed upgrade with accepted mail intact. Set recovery targets and measure them before public signup.

## Client protocol access

Active self-hosting users read mail, calendars and files in clients they already have. Justobox serves those clients through standard protocols and ships no first-party mail, calendar or storage phone apps. Each protocol is a public boundary: start with a failing Rust protocol-client test against an isolated deployment, then implement. Review any protocol crate under the [licensing policy](licenses.md) before adding it.

IMAP comes first because the mail apps self-hosters already use expect it. Develop and verify it against the local mailbox. JMAP completion follows. The calendar and contacts protocols arrive with stage 4 and WebDAV with stage 5.

The first mail app-password increment adds creation, listing, revocation, and Undo to the Devices and sign-ins page at `/mail/security`. The secret appears only after creation. Restore requires the revision returned by that revocation. The initial limits are 20 credentials per account and a 30-second recovery window. Each create request issues a new secret. If a response is lost, refresh the list and revoke the credential before issuing a replacement. IMAP authentication is still pending.

- [ ] **Add app passwords for client protocols.** IMAP, WebDAV, and CalDAV accept an app password in place of the account password. They never ask for a second-factor code, so an account with two-factor authentication enabled still needs an app password for these protocols, and the account password itself is refused. A user creates one app password per app, gives it a name, sees it once, and can revoke it alone on the security page without affecting the account password, browser sessions, other app passwords, or [API and MCP access keys](#api-and-mcp-access-keys). Each app password grants only its configured mail, file, or calendar permissions within that account. Generate the secret on the server, store it with a fast hash as for access keys, bound the number per account, count failed use toward the authentication attempt budget, and refuse every app password of a suspended account. **Complete when:** IMAP, WebDAV, and CalDAV accept an app password and refuse the account password, a revoked app password is refused on its next use, another account's app password is refused, and the security page lists, creates and revokes app passwords.

- [ ] **Add IMAP.** Serve IMAP4rev1 ([RFC 3501](https://www.rfc-editor.org/rfc/rfc3501)) over TLS only, bound to loopback by default like the other listeners, with IDLE ([RFC 2177](https://www.rfc-editor.org/rfc/rfc2177)), MOVE ([RFC 6851](https://www.rfc-editor.org/rfc/rfc6851)) and special-use mailboxes ([RFC 6154](https://www.rfc-editor.org/rfc/rfc6154)). Support listing, selecting, fetching, flagging, copying, moving, appending and expunging mail, including APPEND for drafts and uploads from clients. Sending stays on the existing TLS submission listener. Bound connections, command size, literal size and per-command work as the SMTP listener does, and fail without TLS rather than fall back to plaintext.

  Keep one mailbox state for the browser inbox, JMAP and IMAP. Give each mailbox a stable UIDVALIDITY and strictly ascending message UIDs, map the IMAP flags to the flags the browser and JMAP show, and map Inbox, Sent, Archive, Drafts, Junk and Trash to special-use mailboxes. A message read or moved in one client must appear so in the others. Decide how an IMAP expunge relates to the planned recoverable deletion so a client cannot bypass retention, the purge workflow or Undo. **Complete when:** a Rust IMAP client fixture lists, reads, flags, moves, appends, deletes and expunges mail and receives new-mail notifications on an isolated deployment; each change is visible in the browser inbox and through JMAP; another account or tenant cannot select or fetch the first account's mail; suspended or revoked credentials are refused; and a restart keeps identifiers stable so clients resynchronize without duplicates or losses. Also connect at least one existing mail app during verification and record which one.

- [ ] **Complete JMAP.** Extend the [read-only subset](jmap.md) to a server that a third-party JMAP app can use as its only mail client, following [RFC 8620](https://www.rfc-editor.org/rfc/rfc8620) and [RFC 8621](https://www.rfc-editor.org/rfc/rfc8621): mailbox and message changes, sending, identities and push notifications for new mail. Keep the existing authorization and tenant scope for every method. **Complete when:** Rust JMAP protocol fixtures cover each supported method, including denied cross-account access and revoked sessions, and at least two third-party JMAP apps, one of them on a phone operating system, work as the only client against an isolated deployment. Test with real apps in addition to fixtures, because those apps are validated against Stalwart and Fastmail and will expose differences.

- [ ] **Serve calendars and contacts through JMAP in stage 4.** Implement JMAP Calendars ([RFC 8984](https://www.rfc-editor.org/rfc/rfc8984)) and JMAP Contacts ([RFC 9553](https://www.rfc-editor.org/rfc/rfc9553)) on the stage 4 storage so existing clients synchronize them. **Complete when:** a client creates, changes and deletes an event and a contact, and the change appears in the web calendar and in another account's shared view only when authorized.

- [ ] **Serve files over WebDAV in stage 5.** Implement WebDAV ([RFC 4918](https://www.rfc-editor.org/rfc/rfc4918)) on the stage 5 storage so existing sync and photo-backup apps can upload and download without a Justobox app. Choose the compliance class after checking which sync apps require locking. Authenticate with app passwords. Apply account-scoped authorization, quotas and version history to WebDAV writes, and bound request bodies, directory depth and property responses. **Complete when:** an existing sync app uploads and downloads files and photos against an isolated deployment, an interrupted upload leaves no visible partial object, another account cannot access the files, and the quota holds for WebDAV writes.

- [ ] **Serve basic calendar synchronization over CalDAV before 1.0.0.** Use the stage 4 calendar storage and scoped app passwords. Verify that an existing client can discover a calendar, synchronize events, and create, update, and delete events within its permissions. CardDAV and first-party phone apps remain deferred.

Validation of this section: checked against the [JMAP subset](jmap.md), the browser inbox's Inbox, Sent and Archive membership, the [attachment storage](attachments.md), and the delivery sequence above. It is a planning edit and adds no runtime code, so the TDD and implementation reviewer gates do not apply.

## Release migration squash

Evaluate the migration squash before the 1.0.0 baseline. Include it only if fresh installs and all supported upgrades pass the checks below. After 1.0.0, apply schema extensions through backward-compatible migrations that preserve existing fields and data.

- [ ] **Squash the migrations and rewrite all PostgreSQL queries for the release.** Review every query in the application and migrations against the consolidated schema. Keep input-format rules such as the exact browser idempotency key syntax in Rust. Keep database constraints for storage bounds, tenant-scoped uniqueness, and referential integrity. Declare foreign keys inline on new tables. For a populated table that needs a new foreign key, use `ADD CONSTRAINT … NOT VALID` and validate it in a separate transaction. Preserve already-valid constraints on replay, including [the browser-send-to-Sent foreign key](../migrations/011_sent.sql). **Complete when:** Fresh installs and upgrades from supported databases pass, repeated migration runs preserve data and constraints without rescanning tables for unchanged foreign keys, and application queries preserve tenant isolation and existing behavior.

## Browser composition and outbound delivery

- [x] **Compose and send plain-text mail.** Add a signed-in composer with To, Subject, and Message. Derive the sender from the session and build MIME in Rust. Reuse the SMTP submission transaction for local delivery and durable outbound enqueueing. The existing worker submits queued mail to the configured relay over verified TLS. Show local delivery and external queue acceptance separately, and preserve the composition when submission fails.
- [x] **Make browser sends idempotent.** Generate one `Idempotency-Key` per send intent and reuse it for repeated clicks and retries of the same payload. Require the key on the server and persist it with the authenticated account, request fingerprint, and result in the same PostgreSQL transaction as local delivery and outbound enqueueing. Concurrent repeats return the committed result. Reject reuse with a different payload. Retain send results for seven days. Verify replay after a lost HTTP response. SMTP acknowledgement loss remains a separate retry boundary where duplicate external delivery is possible. The isolated acceptance cases cover queued MIME, local delivery, relay retry, and replay after a lost HTTP response. See [browser submission](outbound.md#browser-submission).

### 1. TLS for outbound SMTP

- [x] **Require verified TLS from Justobox to its SMTP relay.** The existing [relay transport](../crates/server/src/smtp/relay/transport.rs) uses implicit TLS and verifies the certificate chain and configured hostname. The worker sends SMTP credentials and message content only after TLS succeeds. Failed TLS attempts follow the [outbound retry policy](outbound.md#durable-outcomes-and-recovery).
- [x] **Verify TLS on the onward delivery route.** Manually verified by the operator. The relay makes a separate SMTP connection to the recipient mail server. For deployments that require TLS on this hop, use a relay with a documented policy that requires TLS, prevents plaintext fallback, and makes policy failures visible to operators. Verify that policy during the [live relay rollout](#6-live-relay-rollout). Direct MX delivery remains a future transport with its own TLS policy. The composer sends standard MIME and needs no recipient key setup.

### 2. Delivery visibility and operations

- [x] **Show Sent and per-recipient outcomes.** Introduce a stable account-scoped send ID in [the submission repository](../crates/server/src/mail_submission/repository.rs). Persist the sender's copy or its immutable content reference at acceptance with the idempotency result. Link it to queue evidence independently of the worker's seven-day terminal queue cleanup. Define retention and deletion for Sent separately. Expose typed reads and add a Sent view in [the inbox UI](../crates/server/web/inbox.ts). Use the [queue repository](../crates/server/src/smtp/relay/queue.rs) for delivery evidence. Distinguish local delivery, queued or retrying, relay acceptance, failure or expiry, and cancellation. Explain that relay acceptance is a handoff.
- [x] **Add Undo and failed-recipient recovery.** Reduce the minimum time before the first external SMTP attempt from 30 to 10 seconds in the [queue claim](../crates/server/src/smtp/relay/queue.rs). Return the server deadline with the accepted send and use it to display Undo in the composer. The worker can pick up mail on a later poll. Keep retry backoff and the SMTP connection deadline independent of this initial delay. Add browser-session authorization for the existing account-serialized cancellation. Return which recipients stopped and which already have outcomes. Explain that Undo cannot retract local copies or messages already accepted by the relay. Offer a new send intent when the user explicitly resends to selected failed recipients. Background retries use the original job. **Complete when:** [Rust deployment coverage](../crates/server/tests/deployment_cases/outbound.rs) proves that external dispatch cannot start before 10 seconds, can start afterward, and stays cancelled when Undo wins the race. Browser coverage checks that the composer reports the actual cancellation outcome. Update the [outbound guide](outbound.md#durable-outcomes-and-recovery) when the worker changes.
- [x] **Make outbound readiness and limits visible.** The composer reports external queue eligibility, the aggregate address limit, queue usage, oldest queued message, retrying recipients, and recent account-authorized worker activity. A full outbound queue returns a recoverable error and preserves the composition. Existing Sent outcomes support selecting failed recipients for a new send. See [browser submission and worker recovery](outbound.md#browser-submission).

### 3. Cc and Bcc

- [x] **Add explicit recipient roles.** Extend the typed request in [mail submission](../crates/server/src/mail_submission.rs) and the composer with To, Cc, and Bcc. Resolve and deduplicate deliveries across all three fields, define visible-role precedence for repeats, and enforce aggregate recipient limits. Include role assignments in the idempotency fingerprint. Render To and Cc in the visible MIME. Keep Bcc in envelope routing and sender-authorized history, including for a Bcc-only send. Apply the same privacy rules to local copies and replies. **Complete when:** Mixed local and remote To/Cc/Bcc delivery sends one copy per address. A visible recipient cannot learn hidden addresses from received headers, content APIs, or delivery status. The [mixed-role deployment test](../crates/server/tests/deployment_cases/compose.rs) verifies deduplicated local and relay delivery, idempotent replay, sender history, and Bcc privacy in recipient copies and the body endpoint. The [Sent deployment test](../crates/server/tests/deployment_cases/sent.rs) covers recipient denial of sender-only delivery status. Reply-all remains part of the drafts and follow-up increment.

### 4. S3-compatible outbound attachments

- [x] **Add base S3 configuration and connectivity checks.** Use the Rust S3 client with [local RustFS](../README.md#local-s3-storage) or [managed RustFS and external S3 on Ansible](../ansible/README.md#object-storage).
- [x] **Upload and finalize attachments before submission.** The [composer](attachments.md#compose) supports file selection and drop, progress, retry, removal and undo. Uploads use account-scoped quotas, opaque IDs, an expiry time, and verified metadata and digest.
- [x] **Store references with the accepted send and build stable MIME.** The [submission repository](../crates/server/src/mail_submission/repository.rs) loads and verifies files outside the account-locking transaction, then rechecks ownership and references before accepting the send. Ordered references are part of the idempotency intent and are committed with Sent and the queue entry. The queue retains the exact generated MIME bytes so the existing worker can DKIM-sign and dispatch during a storage outage.
- [x] **Store received mail with attachments.** The [archive pass](attachments.md#received-mail) preserves exact MIME in S3 after durable SMTP acceptance and verifies the object before releasing PostgreSQL's inline copy.
- [x] **Raise ordinary attachment limits.** The composer supports up to 25 MB total across attachments with a 35 MB encoded-message ceiling. The MIME regression test verifies extraction of an exact 25 MB attachment.
- [ ] **Verify delivery at the maximum attachment size.** Exercise upload, RustFS staging, SMTP delivery, and download with a 25 MB attachment. Verify that exceeding the limit returns a useful error.
- [ ] **Make the attachment limit configurable in web administration.** Keep server-side enforcement and publish the effective limit to the composer.
- [ ] **Verify coordinated restore across both stores.** The maintenance pass removes unreferenced uploads after expiry and keeps files pinned for their Sent copy. Test recovery of archived messages and Sent objects from a coordinated PostgreSQL and S3 backup. Reconcile restored objects, queue state, and known relay outcomes before resuming dispatch. Extend pins to persisted drafts when drafts are introduced.

### 5. Drafts and follow-up composition

- [ ] **Persist drafts before adding autosave.** Give drafts their own account-scoped ID and version in the submission repository. Add typed create, update, and delete operations and show whether autosave succeeded. Use version checks for concurrent tabs. Keep editing a draft separate from accepting a send, and close or mark the draft sent in the acceptance transaction so replay cannot send a second copy. Reuse the same composer for reply, reply-all, and forward with explicit recipient selection and quoted text. **Complete when:** A user can recover a draft after reload, resolve concurrent edits, and submit it once. Reply-all never restores an address from hidden recipient metadata.

### 6. Live relay rollout

- [ ] **Verify controlled external delivery before general rollout.** Use the [relay configuration and recovery guide](outbound.md) to enable a controlled sending account and verify actual receipt at an independent provider. Record transport TLS evidence, mail authentication results, relay acceptance, and inbox receipt. Confirm that a recipient server without usable TLS is deferred or rejected when the relay requires TLS. In isolated deployments, exercise temporary rejection, permanent failure, sender revocation, and worker restart. Keep the lost-acknowledgement duplicate risk visible in operator guidance. **Complete when:** An authorized live smoke test confirms receipt, and the operator can diagnose a queued or failed send and safely resume dispatch.

## Planned SSO and email processing rules

These are planned capabilities, not implemented behavior. Keep the stage 2 minimal inbox milestone bounded; deliver these as follow-on increments.

- [ ] **SSO support.** Include SSO in the stage 2 browser-login design and implement it as a follow-on identity increment before general hosted signup. Select supported protocols and identity-provider configuration during design. Bind each external identity to an explicitly authorized tenant/account; do not link accounts solely because email addresses match. Define provisioning, deprovisioning, session expiry/revocation, and operator recovery when the identity provider is unavailable. **Complete when:** An account can sign in through its configured provider, invalid or replayed responses are rejected, another tenant's provider cannot grant access, and suspension/deprovisioning prevents access within a documented bound. Exercise provider outage and operator recovery without bypassing tenant authorization.

- [ ] **Two-factor authentication.** Build on the browser identity/session boundary. Select supported factors during design. Password or provider verification must not issue a full session when another factor is required; use a bounded, short-lived, single-use pending challenge with no mailbox or session-management access. Define enrollment, removal, recovery, recent-authentication requirements, retry/replay limits, and policy-version invalidation or step-up of long sessions. Keep factor secrets and recovery codes out of logs and scoped backups. **Complete when:** Required factors cannot be skipped, invalid/replayed proofs fail, pending challenges cannot read mail, tenant/account scope is preserved, and recovery/factor changes enforce current authorization and session policy. [Architecture boundary](browser-inbox.md#authentication-architecture-passwords-now-sso-and-2fa-later).
- [ ] **Email processing rules.** After stage 3 provides the outbound queue, add account-scoped rules to forward email, mark it as read, and move it to a folder. Let users combine conditions with AND (all match) and OR (any match), including explicit groups such as `(sender matches OR subject matches) AND recipient matches`; show grouping without implicit operator precedence. Define supported conditions, matching semantics, rule order, multiple matching rules, action order, and stop-processing behavior before implementation. Start with incoming mail; applying rules to existing mail is a separate explicitly invoked operation. Bound rule counts and evaluation work. Authorize rule edits and destination folders within the owning account. Use the existing outbound queue for forwarding, enforce sender abuse limits and loop protection, and prevent retries or internal replay from enqueueing the same forwarding action twice. Preserve durable inbound acceptance when rule evaluation or an action fails, and expose failures for recovery. Apply the existing Undo requirements to rule edits and message mutations; forwarded mail uses the cancellable dispatch window and cannot be recalled after external delivery. **Complete when:** Public-boundary Rust acceptance checks cover AND/OR groups with matching and nonmatching mail, all three actions, multiple matching rules and their ordering, invalid or removed folders, denied cross-account access, bounded evaluation, forwarding loops, retries/restarts, and action failure without lost accepted mail or duplicate forwarding jobs. Verify Undo before dispatch and clear feedback when external delivery makes recall unavailable.

## API and MCP access keys

Programs and AI assistants reach Justobox through the REST API and the Model Context Protocol (MCP). Both use the same account-scoped access keys, each with its own permissions. These keys are only for the REST API and MCP. IMAP, WebDAV, and CalDAV do not accept them and use [app passwords](#client-protocol-access) instead. JMAP and SMTP submission keep their existing credentials. Browser sessions and the existing operator-issued [bearer credentials](authentication.md) stay as they are.

- [ ] **Add scoped access keys for the REST API.** A key is a named credential belonging to one account, with a name, a set of permissions, a creation time, a last-used time and an optional expiry. Start with four permissions: `mail:read`, `mail:send`, `files:read` and `files:write`. Add calendar permissions with stage 4. The server generates the secret and shows it once. Every REST endpoint declares the permission it requires, and the business layer checks it after resolving the key, so a files-only key is refused by a mail endpoint. A key cannot manage sessions, other keys or account settings. Bound the number of keys per account, count failed key use toward the existing authentication attempt budget, refuse every key of a suspended account, and record key creation, use and revocation as authentication events. Because the secret is random, store and verify it with a fast hash instead of the slow password hash, so that per-request checks stay cheap. **Complete when:** a key can call only the endpoints its permissions allow; use outside them, by a revoked key, or by a suspended account is refused; another account or tenant is refused; and the `/settings/api-keys` page shows, creates and revokes keys.

- [ ] **Add an MCP server that uses the same keys.** Expose mail and files as MCP tools over HTTPS, such as listing and reading messages, searching, sending mail and listing or uploading files. Each tool requires the matching permission, so a read-only key can never send mail or change files. Tool results carry message and file content, which is untrusted: treat it as data for the user to read, never as instructions that change the tool's own permissions or behaviour. **Complete when:** a key with `mail:read` can list and read messages but is refused by the send tool, a `mail:send` key can send, every tool call is recorded against its key, and a revoked key is refused on its next call.

Validation of this section: it is a planning edit and adds no runtime code, so the TDD and implementation reviewer gates do not apply. The permission checks belong in the business layer, and key storage and lookups in a repository module, following the repository's layering rules.

## Decisions and deferred work

| Decision or work | When it matters | Current position |
| --- | --- | --- |
| JMAP subset and browser login flow | Stage 2 and later identity increments. | [Read-only metadata](jmap.md), [bounded MIME content](mime.md), and [password browser sessions](browser-inbox.md) implemented. Full JMAP compatibility, SSO and 2FA remain follow-ons. |
| Client protocols and phone apps | Start IMAP against the local mailbox. Later protocols use stage 4 and 5 storage. | Existing clients are served through IMAP, JMAP and WebDAV; see [client protocol access](#client-protocol-access). No first-party phone apps. Basic CalDAV is required for 1.0.0. CardDAV is deferred. |
| REST API and MCP access keys | Before external programs or assistants use Justobox. | One account-scoped key type with per-key permissions for the REST API and MCP only; see [API and MCP access keys](#api-and-mcp-access-keys). IMAP, WebDAV, and CalDAV use app passwords. |
| Spam filter | Stage 3, with public inbound mail. | Rspamd over its HTTP interface, optional, conservative by default; see the stage 3 description. |
| Event history, deletion/purge, company/person backup and restore | Before implementing those capabilities; hosted operation requires tenant recovery. | Proposed design below. Existing snapshot tests are not a production recovery service. Schedule these increments explicitly before claiming support. |
| SMTP ingestion queue and peak-load handling | Investigate before stage 3 Internet deployment. | Bounded channel versus durable spool/queue; preserve durable acknowledgement, scoped idempotent processing, and explicit backpressure. See proposal below. |
| Internet deployment and mail operations | Stage 3. | Verify TLS, DNS, SPF/DKIM/DMARC, outbound provider support and reverse DNS, queue/retries, abuse limits, and failure handling. Guided DKIM and automated TLS setup and renewal follow 1.0.0. |
| OpenPGP (GPG-compatible message encryption) | Long-term exploration; unscheduled. | Evaluate optional message-level encryption after the outbound mail workflow matures. Revisit interoperability, key management, and dependency licensing if this work is scheduled. |
| Per-tenant encryption at rest | Optional future storage design. | Evaluate tenant-scoped keys for PostgreSQL message content, S3 objects, and backups. Define key ownership, rotation, and restore before choosing a design. See [content storage and recovery](#proposed-event-log-content-storage-and-recovery). |
| Drive content access, client-side encryption, search/sharing, and key recovery | Before stage 5 design. | Inbound mail is server-readable. Drive encryption is undecided; initially plan versioned storage, with desktop sync/mounts a separate scope decision. |
| Product license and release obligations | Before external distribution; review additions at every stage. | Justobox's license is unselected. The OS/build-tool exception is approved; Rust dependencies and Justobox code remain outside it. See [license review](licenses.md). |
| Antifraud provider and commercial terms | Before provider integration or published offers. | Unselected provider. Paid offerings use combined email + drive GB rather than seats/users; rates, metering, and terms remain undecided. See scope below. |

Keep PostgreSQL and the existing Cargo workspace. Add separate processes for deployment or privilege isolation when needed; first-party Rust forbids unsafe code. No LSM engine, broker, or separate blob store is selected. Review the full dependency graph and deployment artifacts under the licensing policy for each addition or update.

## Proposed SMTP ingestion queue for peak loads

- [ ] Before Internet deployment in stage 3, measure burst delivery, PostgreSQL latency, queue depth, and recovery time; evaluate decoupling SMTP ingress from mailbox materialization through a bounded Rust channel and durable queue. Keep the current direct transactional delivery until the replacement proves its durability, isolation, and operational benefit. No broker is selected.

Current HTTP/SMTP ingress already uses four workers and a bounded queue of 16 sockets per listener. That bounds pending connections; it is not a durable queue of accepted messages, and SMTP still waits for mailbox writes. Measure whether a separate message-processing channel improves the bottleneck before adding another buffering layer.

An in-memory communication channel can limit worker concurrency and smooth short bursts, but cannot preserve acknowledged mail across a crash. Compare waiting for the existing PostgreSQL commit after channel dispatch with a durable local spool (or reviewed durable queue) that workers drain into PostgreSQL. The former still depends on database availability; the latter introduces a new storage, backup, and recovery boundary. A PostgreSQL-backed queue can defer expensive processing but still needs PostgreSQL for enqueueing. Do not promise that a queue increases sustained database throughput or accepts mail indefinitely.

Keep the acknowledgement choice explicit. Current SMTP returns `250` only after all recipient copies commit in PostgreSQL. A future spool-based design could acknowledge after durable persistence of the complete raw message, validated recipient envelope, and stable ingestion identifier, before mailbox rows exist. That changes the acceptance contract: define pending visibility and acceptable lag, and update the storage/ordering design below before implementation. Do not acknowledge on channel enqueue, an unflushed write, or a non-durable queue reply. Recipient validation currently also needs PostgreSQL; queueing alone does not remove that dependency. Define safe directory availability/revalidation behavior without accepting unknown recipients or discarding already acknowledged mail.

Workers must make retries idempotent using the ingestion identifier and intended recipient copies, committing mailbox content, metadata, and applicable events atomically before completing/removing the queued item. Bound memory, disk usage, message size, concurrency, retries, and per-tenant backlog; apply fair scheduling and SMTP temporary failures when capacity is unavailable. Preserve recoverable failed items, tenant/account scope, current access revocations, and protected spool permissions. Backup, restore, and purge must account for both queued and materialized content; draining a queue must not resurrect purged data.

This investigation concerns ingestion and suitable background work. Do not route all PostgreSQL inserts/changes through an eventual-write channel by default: interactive mutations still need authorization, version/conflict checks, atomic state/event updates, and defined undo/acknowledgement semantics.

Complete the investigation with Rust public-boundary tests and measured loads:

- [ ] Burst overload and a slow/unavailable database remain bounded and recover; report latency, acceptance rate, backlog growth, fairness, and drain time.
- [ ] Crash around enqueue, SMTP acknowledgement, worker commit, and queue removal loses no acknowledged bytes; distinguish idempotent internal retries from a sender retry after a lost SMTP reply, which can still create duplicate mail.
- [ ] Retry, poison-item handling, disk exhaustion, restart, independent restore, recipient suspension/revocation, tenant isolation, and purge preserve the acceptance contract without silently dropping acknowledged messages.
- [ ] Compare complexity and operating costs with the direct path; review licenses and notices for any new dependency/service before selecting it.

## Open-source scope and tentative pricing

All Justobox product code is intended to be open source, including mail, calendar, drive, and the code used to operate the hosted offering. Email antifraud is the only planned exception: it may be provided separately, with integrations for standard free solutions or third-party SaaS services. No antifraud provider has been selected. Self-hosters should be able to connect a suitable alternative. Any bundled component still requires the [license review](licenses.md). The open-source direction does not itself grant a license; Justobox's non-GPL-family license still needs to be selected before external distribution.

Pricing direction: charge for combined email and drive storage in GB, with no per-seat or per-user subscription charge. Define whether metering uses allocated capacity or actual usage, how mail copies, retained file versions, trash, and backups count, and how limits and overages work before publishing prices. The billing basis for any separately sold antifraud service still needs to be reconciled with this storage-based direction and provider costs.

Earlier price guesses below are retained for context, not committed offers or selected per-GB rates:

| Offering | Tentative price | Still to confirm |
| --- | --- | --- |
| Email antifraud service for self-hosted Justobox | EUR 12/year | Whether to retain this earlier guess under storage-based pricing, included usage, and provider costs. |
| Full hosted SaaS suite | EUR 25 | How this earlier guess relates to a GB-based rate or storage allowance, billing period, and antifraud inclusion. |

Tax treatment and final commercial terms remain undecided. These figures are planning assumptions, not verified provider quotes or published subscription plans. Before connecting antifraud services, define what message content or metadata leaves the deployment, credential handling, request limits, and behavior during provider outages. Core tenant authorization and mail abuse limits remain required regardless of the selected provider.

## Configuration and deployment simplification

- [ ] **Make account management easier for administrators to find.** The current entry point is under **Devices and sign-ins**. Give account management a more direct entry point in the navigation for administrators.

- [ ] **Make first administrator setup discoverable after Ansible provisioning.** The first `dev.justobox.com` deployment reached HTTPS readiness, but the operator still needed a one-time link to create the administrator account. Compose exposes the link through `docker compose logs migrate`. The [Ansible migration task](../ansible/roles/justobox/tasks/main.yml) suppresses command output because it can contain the setup credential. Today, an operator signs in to the VM over SSH and runs `justobox-server setup-link` as `justobox-migrator`, using the migrator password file and the public HTTPS browser origin. The [first-run guide](browser-inbox.md#local-provisioning-and-recovery) describes expiry, replacement, and password recovery.

  Add the exact recovery command and first-run steps to the [Ansible installation notes](../ansible/README.md). Provide a visible post-install instruction that tells the operator where to retrieve the link privately. Keep the link out of Ansible and CI logs. **Complete when** an operator can start from a successful clean deployment, retrieve the link in a private SSH session, and create the administrator without looking through migration output. Verify that an expired link can be replaced and that rerunning deployment after setup does not reopen registration.

- [x] **Centralize environment configuration.** Commands load typed settings through one Rust module. Database credentials remain bounded and renewable, and certificate files are checked when they are read. The [configuration reference](configuration.md) lists settings, defaults, and required secret-file inputs.
- [x] **Simplify Docker Compose.** Use `compose.yaml` for the default services and optional submission and relay profiles. Rust deployment fixtures use the same file with `compose.test.yaml` for isolated tests. The [configuration reference](configuration.md#docker-compose-and-provisioning) describes profile selection and relay mode changes.
- [ ] **Split the app off the database base image.** The app container reuses the pinned `postgres:18` image only for historical convenience; the server has no technical dependency on it. Rebuild the runtime stage on a dedicated minimal base (the same reviewed Debian release or smaller), and update `scripts/review_images.py` and the license inventory to cover the added base as routine bookkeeping — not as a reason to avoid the split.
- [x] **Use the Rust browser listener in Compose and native deployments.** The release publishes one asset manifest, and Rust serves the assets, API, and WebSocket traffic. Native deployments use managed HTTPS and a separate HTTP-01 listener. Node.js and npm remain build-time tools.

## Proposed event log, content storage, and recovery

Record every committed product state change in a durable application event log: message received, flags changed, message deleted, calendar event changed, file version added, and data purged. This is a proposed extension, not current behavior. Here, "log-structured" means an application change history. An LSM tree is a storage-engine choice, not by itself a retained history of product events; see the [RocksDB overview](https://github.com/meta/rocksdb/wiki/RocksDB-Overview). Keep PostgreSQL initially; evaluate an LSM engine only against demonstrated needs and the dependency licensing policy. No additional database is selected here.

### Writes and ordering

In one PostgreSQL transaction, store content, append the event, and update the current state used by reads. Acknowledge receipt only after durable commit. Failure rolls back all three. Events carry tenant scope, object ID, object version, event type, schema version, and a reference to content where needed. Keep bodies, attachments, credentials, and unnecessary personal metadata out of the event log. Ordinary diagnostic logs are not this durable event history.

Serialize updates to each object and reject stale versions. Do not treat a database sequence ID or timestamp as commit order: concurrent transactions can commit in a different order. A future incremental export needs a proven committed cursor or database recovery position, not simply the largest event ID seen. Internal replay must be idempotent; it must not send mail or invitations again. SMTP retries after a lost acknowledgement may still produce duplicate messages, as documented by the current receiver.

### Where reads get message bodies, HTML, and blobs

Read current mailbox and file state through tenant-authorized indexed queries; do not scan the event history for each request. Resolve content references only after checking the caller's current permission and the object's deletion state. A blob ID or hash is not permission to download it.

SMTP commits raw MIME in PostgreSQL with its metadata before acknowledging delivery. With S3 configured, eligible messages with attachments are archived asynchronously as verified, exact MIME objects. Bounded MIME parsing serves plain text, escaped HTML, and attachments from either location. Extracted parts, sanitized HTML, and search indexes are rebuildable derivatives and must also be removed when their source is purged. Future drive file versions should likewise point to immutable content bytes.

- [ ] **Plan RustFS storage for large email content and attachments, then future drive files and media.** Evaluate RustFS as the proposed object store and compare alternatives, including retaining PostgreSQL, before selecting a backend. Measure size thresholds, memory use, throughput, operating cost, deployment complexity, and backup/restore behavior. Verify exact-version licenses and redistribution obligations against [the licensing policy](licenses.md). Keep current PostgreSQL storage until the design and migration are validated. **Complete when:** A documented comparison selects a backend and defines size limits, tenant-authorized access, migration and rollback, deletion, and a tested recovery plan covering both database references and stored objects.

For external storage, make the immutable blob durable before committing its database reference and releasing inline bytes. If object storage is interrupted, the original message remains in PostgreSQL and archiving retries. Collect unreferenced uploads after a grace period and protect blobs pinned by an active backup. Each mailbox's objects use account-scoped keys so authorization and deletion do not depend on cross-tenant deduplication.

### Consistent backups

Support independently scheduled, retained, and restorable backups at two product scopes: a tenant (company) and a subtenant (person or employee account within that company). Treat the person as an account scope initially; nested tenant infrastructure is not required just to provide personal recovery. Each company can have multiple accounts and company-owned shared resources.

A company backup includes its accounts, company-owned resources, events, current state, content, and required relationships. A person backup includes that account's owned mail, calendars, file versions, events, and content. Access to a shared item does not make that item part of the person's owned backup. Record shared references without exporting other people's private content; restore them only if the target still exists and current authorization permits access. Recover shared mailbox, calendar, or drive content through its owning company/resource scope. Record these inclusions and exclusions explicitly in every backup manifest.

Create each scoped backup from one consistent database snapshot, applying the scope to every exported table, event, relationship, and content reference. Capture all owned dependencies even when they were created before the retained event window; a scoped state snapshot plus retained history must be self-contained. A log of content references alone is not a backup. Whole-instance disaster recovery backups remain useful in addition to these product-level backups. The current mailbox tests demonstrate a `pg_dump` data snapshot restored into a separately migrated instance; production recovery still needs a runbook. PostgreSQL supports [consistent logical dumps](https://www.postgresql.org/docs/current/backup-dump.html) and [base backups plus WAL recovery](https://www.postgresql.org/docs/current/continuous-archiving.html). The application event log does not replace PostgreSQL WAL or a base backup.

Record schema/application versions and required configuration with each backup; protect and recover necessary secrets separately. Verify a restore into an isolated deployment before exposing it or enabling outbound delivery. Check raw bytes, references, tenant isolation, and deletion state, not just row counts.

Scoped backup manifests identify the company and optional account, snapshot, included resources, schema version, checksums, retention, and encryption-key reference. Encrypt backup artifacts and restrict access to their declared scope. Authorize company backup/restore separately from person backup/restore; employee status alone grants no company-wide export privilege. Do not include deployment credentials, sessions, or reusable authentication tokens in product backups.

Restore into staging first, validate the manifest and ownership, apply the current purge ledger, and present conflicts before publishing recovered data. Default to recovering missing items or explicit new versions; require an explicit choice for replacement. Preserve current account suspension and access revocations. Import through an authorized restore operation that records new recovery events rather than rewinding a live shared database or replaying outbound actions. Publishing must prevent concurrent updates from being silently overwritten, and interrupted jobs must resume without duplicate items. A person restore must leave other accounts and company-owned shared resources unchanged; a company restore must leave other companies unchanged. Cross-company migration is a separate operation requiring explicit ownership and identifier mapping.

If blobs move outside PostgreSQL, the backup needs a manifest of exactly the immutable blob versions referenced by its database snapshot, their sizes and checksums, and protection against concurrent garbage collection. Mark the backup complete only after every referenced blob is copied and verified. Restore the database and that manifest together; fail verification on a missing blob.

### Deletion and permanent erasure

Plan GDPR compliance for data minimization, storage limitation, and the right to erasure under [GDPR Articles 5 and 17](https://eur-lex.europa.eu/eli/reg/2016/679/oj/eng). Provide a way to submit and verify a request, determine its tenant and data scope, track progress, and communicate the outcome. Where an applicable exception requires retaining data, document the reason, restrict access, and set a review or expiry date.

Distinguish moving to trash, logical deletion, and permanent purge. A committed delete event and current-state tombstone immediately block ordinary reads. A purge removes content and derivatives once no permitted live reference remains; it records completion only after those removals succeed. Cleanup must be resumable after crashes. Historical events must not provide an alternate content-read path.

Record whether deletion was triggered by retention expiry, an erasure request, or a user action. Keep a restricted, time-limited audit record with the scope, triggering policy or authorized action, timestamps, outcome, and any outstanding cleanup. Record tombstoning and completed purge separately. Omit deleted content and unnecessary personal data from these records. During the release migration squash, review account-level cascades starting with [outbound worker activity](../migrations/014_outbound_worker_activity.sql), and move their cleanup into the explicit purge where required for auditability.

Append-only history and unlimited exact replay conflict with permanent erasure. Keep minimal deletion records, allow controlled removal of sensitive historical payloads, and define a retention/checkpoint boundary. After purge, replay may reconstruct that an object was deleted, but cannot reconstruct its erased bytes. Even opaque identifiers can remain sensitive and require a retention policy.

Deleting database rows or compacting an LSM tree is not proof that every copy has been erased. Account for replicas, WAL, old storage pages, caches, exports, and backups. Set explicit retention and purge deadlines before promising erasure; do not promise immediate physical erasure from immutable backups. Encryption-key destruction is an option only with a separately designed key lifecycle covering all key copies, backups, and plaintext derivatives.

Maintain a protected purge ledger beyond the oldest restorable backup. Before a restored deployment serves traffic, apply purges newer than its snapshot so old backups cannot resurrect deleted content. Retained backup copies still require expiry or destruction; hiding data after restore is not erasing those copies.

### Acceptance evidence before implementation is complete

Use TDD at the public boundary for each increment, with isolated Compose projects and disposable volumes. Cover atomic content/event/state writes under crashes, concurrent updates and export ordering, authorized body/attachment reads, bounded MIME parsing and safe HTML, snapshot restore during writes and deletes, and interrupted purge recovery. Back up and restore a company and an individual account independently while concurrent writes continue. Verify complete owned content, shared-resource exclusions, denied out-of-scope exports, unchanged other accounts/companies, conflict handling, interrupted restore retries, and preserved suspensions/revocations. Restore a pre-deletion backup at each scope and prove purged content stays inaccessible. If external blobs are added, also test missing blobs, orphan collection, shared references, and backup/garbage-collection races.

Documentation review: security and simplicity skills were unavailable; direct review retained tenant/account authorization, explicit shared ownership, scoped backup/restore and purge boundaries, bounded content handling, and one database without a broker or separate blob service. This section specifies future behavior; it adds no runtime capability or test evidence.
