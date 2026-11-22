# Julim implementation plan

Build a self-hosted Rust mail, calendar, and drive suite in one repository. Use the same product artifacts for our hosted service. Implement the application servers ourselves. Use PostgreSQL for transactional storage and reviewed libraries for cryptography, TLS, database access, and parsing.

## Open-source scope and tentative pricing

All Julim product code is intended to be open source, including mail, calendar,
drive, and the code used to operate the hosted offering. Email antifraud is the
only planned exception: it may be provided separately, with integrations for
standard free solutions or third-party SaaS services. No antifraud provider has
been selected. Self-hosters should be able to connect a suitable alternative.
Any bundled component still requires the [license review](licenses.md).
The open-source direction does not itself grant a license; Julim's non-GPL-family
license still needs to be selected before external distribution.

Initial price guesses, not committed offers:

| Offering | Tentative price | Still to confirm |
| --- | --- | --- |
| Email antifraud service for self-hosted Julim | EUR 12/year | Whether this price applies to antifraud, billing unit, usage limits, and provider costs. |
| Full hosted SaaS suite | EUR 25 | Billing period, billing unit, included storage and usage, and antifraud inclusion. |

Tax treatment and final commercial terms remain undecided. These figures are
planning assumptions, not verified provider quotes or published subscription plans.
Before connecting antifraud services, define what message content or metadata
leaves the deployment, credential handling, request limits, and behavior during
provider outages. Core tenant authorization and mail abuse limits remain required
regardless of the selected provider.

## Proposed event log, content storage, and recovery

Record every committed product state change in a durable application event log:
message received, flags changed, message deleted, calendar event changed, file
version added, and data purged. This is a proposed extension, not current behavior.
Here, "log-structured" means an application change history. An LSM tree is a
storage-engine choice, not by itself a retained history of product events; see
the [RocksDB overview](https://github.com/meta/rocksdb/wiki/RocksDB-Overview).
Keep PostgreSQL initially; evaluate an LSM engine only against demonstrated needs
and the dependency licensing policy. No additional database is selected here.

### Writes and ordering

In one PostgreSQL transaction, store content, append the event, and update the
current state used by reads. Acknowledge receipt only after durable commit.
Failure rolls back all three. Events carry tenant scope, object ID, object
version, event type, schema version, and a reference to content where needed.
Keep bodies, attachments, credentials, and unnecessary personal metadata out of
the event log. Ordinary diagnostic logs are not this durable event history.

Serialize updates to each object and reject stale versions. Do not treat a
database sequence ID or timestamp as commit order: concurrent transactions can
commit in a different order. A future incremental export needs a proven committed
cursor or database recovery position, not simply the largest event ID seen.
Internal replay must be idempotent; it must not send mail or invitations again.
SMTP retries after a lost acknowledgement may still produce duplicate messages,
as documented by the current receiver.

### Where reads get message bodies, HTML, and blobs

Read current mailbox and file state through tenant-authorized indexed queries;
do not scan the event history for each request. Resolve content references only
after checking the caller's current permission and the object's deletion state.
A blob ID or hash is not permission to download it.

Initially, raw MIME message bytes remain in PostgreSQL, in the same consistency
boundary as metadata. They are the source for plain text, HTML, and attachments.
The future MIME layer extracts parts using bounded parsing. Render sanitized HTML
with remote content disabled by default; never serve raw email HTML as trusted
application content. Extracted parts, sanitized HTML, and search indexes are
rebuildable derivatives and must also be removed when their source is purged.
Drive file versions similarly point to immutable content bytes.

A separate blob store is deferred until measurements justify it. If introduced,
make an immutable blob durable before committing its database reference, collect
unreferenced uploads after a safe grace period, and protect blobs pinned by an
active backup. Do not introduce cross-tenant deduplication initially: independent
ownership makes authorization and deletion easier to reason about.

### Consistent backups

Support independently scheduled, retained, and restorable backups at two product
scopes: a tenant (company) and a subtenant (person or employee account within that
company). Treat the person as an account scope initially; nested tenant
infrastructure is not required just to provide personal recovery. Each company
can have multiple accounts and company-owned shared resources.

A company backup includes its accounts, company-owned resources, events, current
state, content, and required relationships. A person backup includes that account's
owned mail, calendars, file versions, events, and content. Access to a shared item
does not make that item part of the person's owned backup. Record shared references
without exporting other people's private content; restore them only if the target
still exists and current authorization permits access. Recover shared mailbox,
calendar, or drive content through its owning company/resource scope. Record these
inclusions and exclusions explicitly in every backup manifest.

Create each scoped backup from one consistent database snapshot, applying the
scope to every exported table, event, relationship, and content reference. Capture
all owned dependencies even when they were created before the retained event
window; a scoped state snapshot plus retained history must be self-contained.
A log of content references alone is not a backup. Whole-instance disaster
recovery backups remain useful in addition to these product-level backups.
The current mailbox tests demonstrate a `pg_dump` data snapshot restored
into a separately migrated instance; production recovery still needs a runbook.
PostgreSQL supports [consistent logical dumps](https://www.postgresql.org/docs/current/backup-dump.html)
and [base backups plus WAL recovery](https://www.postgresql.org/docs/current/continuous-archiving.html).
The application event log does not replace PostgreSQL WAL or a base backup.

Record schema/application versions and required configuration with each backup;
protect and recover necessary secrets separately. Verify a restore into an
isolated deployment before exposing it or enabling outbound delivery. Check raw
bytes, references, tenant isolation, and deletion state, not just row counts.

Scoped backup manifests identify the company and optional account, snapshot,
included resources, schema version, checksums, retention, and encryption-key
reference. Encrypt backup artifacts and restrict access to their declared scope.
Authorize company backup/restore separately from person backup/restore; employee
status alone grants no company-wide export privilege. Do not include deployment
credentials, sessions, or reusable authentication tokens in product backups.

Restore into staging first, validate the manifest and ownership, apply the current
purge ledger, and present conflicts before publishing recovered data. Default to
recovering missing items or explicit new versions; require an explicit choice for
replacement. Preserve current account suspension and access revocations. Import
through an authorized restore operation that records new recovery events rather
than rewinding a live shared database or replaying outbound actions. Publishing
must prevent concurrent updates from being silently overwritten, and interrupted
jobs must resume without duplicate items. A person restore must leave other
accounts and company-owned shared resources unchanged; a company restore must
leave other companies unchanged. Cross-company migration is a separate operation
requiring explicit ownership and identifier mapping.

If blobs move outside PostgreSQL, the backup needs a manifest of exactly the
immutable blob versions referenced by its database snapshot, their sizes and
checksums, and protection against concurrent garbage collection. Mark the backup
complete only after every referenced blob is copied and verified. Restore the
database and that manifest together; fail verification on a missing blob.

### Deletion and permanent erasure

Distinguish moving to trash, logical deletion, and permanent purge. A committed
delete event and current-state tombstone immediately block ordinary reads.
A purge removes content and derivatives once no permitted live reference remains;
it records completion only after those removals succeed. Cleanup must be resumable
after crashes. Historical events must not provide an alternate content-read path.

Append-only history and unlimited exact replay conflict with permanent erasure.
Keep minimal deletion records, allow controlled removal of sensitive historical
payloads, and define a retention/checkpoint boundary. After purge, replay may
reconstruct that an object was deleted, but cannot reconstruct its erased bytes.
Even opaque identifiers can remain sensitive and require a retention policy.

Deleting database rows or compacting an LSM tree is not proof that every copy has
been erased. Account for replicas, WAL, old storage pages, caches, exports, and
backups. Set explicit retention and purge deadlines before promising erasure;
do not promise immediate physical erasure from immutable backups. Encryption-key
destruction is an option only with a separately designed key lifecycle covering
all key copies, backups, and plaintext derivatives.

Maintain a protected purge ledger beyond the oldest restorable backup. Before a
restored deployment serves traffic, apply purges newer than its snapshot so old
backups cannot resurrect deleted content. Retained backup copies still require
expiry or destruction; hiding data after restore is not erasing those copies.

### Acceptance evidence before implementation is complete

Use TDD at the public boundary for each increment, with isolated Compose projects
and disposable volumes. Cover atomic content/event/state writes under crashes,
concurrent updates and export ordering, authorized body/attachment reads,
bounded MIME parsing and safe HTML, snapshot restore during writes and deletes,
and interrupted purge recovery. Back up and restore a company and an individual
account independently while concurrent writes continue. Verify complete owned
content, shared-resource exclusions, denied out-of-scope exports, unchanged other
accounts/companies, conflict handling, interrupted restore retries, and preserved
suspensions/revocations. Restore a pre-deletion backup at each scope and prove
purged content stays inaccessible. If external blobs are added, also test missing blobs,
orphan collection, shared references, and backup/garbage-collection races.

Documentation review: security and simplicity skills were unavailable; direct
review retained tenant/account authorization, explicit shared ownership, scoped
backup/restore and purge boundaries, bounded content handling, and one database
without a broker or separate blob service. This
section specifies future behavior; it adds no runtime capability or test evidence.

## Decisions before the first dependency

- Define who may read each product's content. Ordinary inbound mail arrives readable at the receiving server. Decide whether drive requires client-side encryption before designing search, sharing, and key recovery.
- Treat drive initially as versioned file storage. Decide separately whether desktop synchronization or filesystem mounts belong in the first release.
- Apply AGENTS.md to the full dependency graph and deployment artifacts. Record exact versions, source, selected terms, and notices. Review the PostgreSQL container's packages separately from PostgreSQL itself. Resolve whether independently obtained host tools and runtime images meet the intended licensing boundary before choosing a base image. Select Julim's own license separately.
- Use a Cargo workspace with independently testable protocol, storage, and authorization modules. Introduce a separate process when deployment or privilege isolation requires it. Forbid unsafe code in first-party Rust and review dependency use of unsafe code.

## Delivery sequence

| Stage | Work | Acceptance evidence |
| --- | --- | --- |
| 1. Dockerized foundation | Add a Compose environment from the first implementation commit, build the Rust service in Docker, and run PostgreSQL on a private network with a persistent volume. Separate bootstrap, migration, and runtime privileges. Supply credentials at deployment. | From a clean checkout, one documented command starts the stack. The Rust service uses its runtime role to read migrated state, reports unavailable while the database is down, and recovers when it returns. Data survives container replacement. |
| 2. Local mailbox | Implement bounded inbound SMTP, recipient validation, durable message acceptance, tenant-scoped mailbox reads, and a minimal authenticated web inbox backed by a JMAP Mail API. Initially keep message bytes and mailbox metadata in one PostgreSQL transaction. | Deliver a message with an attachment, crash around the commit boundary, and prove every acknowledged message remains readable. Verify another account cannot fetch the message or attachment by identifier. Restore a backup onto an empty instance and repeat the reads. |
| 3. Internet mail | Implement authenticated submission, an outbound queue, per-recipient retries and failure handling, and abuse limits. Configure TLS certificate renewal, DNS, SPF, DKIM and DMARC on a controlled domain. Verify provider support for outbound SMTP and reverse DNS. | Exchange mail with independent providers, check authentication results, reject unauthorized relay, and show that queued deliveries survive a restart. Exercise a lost SMTP acknowledgement and document possible duplicate delivery. |
| 4. Calendar | Add event storage, time zones, recurrence exceptions, invitations, and web editing. Use the existing mail queue for invitations. | Move one occurrence across a daylight-saving transition, accept it from a second account, and verify duplicate invitation delivery has one effect. |
| 5. Drive | Add authenticated uploads, version history, quotas, sharing, revocation, and a web file browser. Measure PostgreSQL backup and restore with representative file sizes before choosing a separate blob store. | Interrupt an upload, retry it, revoke a share, and restore a previous version. Verify quota consistency and access checks across tenants. |
| 6. Hosted operation | Package the tested self-host deployment and operate the same release for invited tenants. Add tenant provisioning, audit events, sender suspension, backup drills, and migration recovery. | Restore one tenant without disturbing another, contain a compromised sender, and recover from a failed upgrade with accepted mail intact. Set recovery targets and measure them before public signup. |

## Implementation and review cadence

The first implementation round ends with the Docker and PostgreSQL acceptance checks in stage 1.

## Current progress

Stage 1 is implemented; see [foundation evidence](foundation.md).

Stage 2 has the internal [mailbox storage boundary](mailbox.md): atomic
recipient delivery, exact raw message bytes, tenant/account-scoped reads, bounded
pagination, and restore checks. A [bounded local SMTP receiver](smtp.md) now
validates active recipients and commits messages before acknowledging acceptance.
Acceptance checks exercise crashes before commit, crashes after acknowledgement,
lost replies, and restoration of SMTP-delivered attachments.
[Account authentication](authentication.md) now verifies operator-issued, hashed,
expiring bearer credentials through `GET /account`, with revocation and suspension
checks. No HTTP content routes exist yet. Next implement JMAP Mail, attachment
extraction, and the minimal web inbox; browser login still needs its own design.
Stage 2 is complete only when its full acceptance evidence above passes.
