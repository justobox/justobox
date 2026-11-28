# Mailbox storage implementation evidence

The increment evidence below records its original verification. Application
acceptance tests and their fixtures now live in Rust; see the current
[test commands and migration coverage](testing.md). Python tests cover only
Python automation.

This is the storage step of stage 2 in [the plan](plan.md). The subsequent
[local SMTP receiver](smtp.md) uses this boundary. The subsequent
[authentication boundary](authentication.md) verifies account identity for
[JMAP metadata reads](jmap.md). No account provisioning API, MIME extraction,
or inbox UI is provided yet.
Raw messages include MIME attachments byte for byte; storing
them does not yet implement an attachment download endpoint.

The [proposed storage design](plan.md#proposed-event-log-content-storage-and-recovery)
describes future event history, content reads, consistent backups, and permanent
purge. The implementation below does not yet provide that event log or deletion.

## Storage contract

`justobox_server::mailbox::Store` accepts a connected runtime PostgreSQL client.
`accept` resolves active recipient addresses, deduplicates exact addresses, and
commits a message row for every recipient in one transaction. Each row contains
both mailbox metadata and the original bytes. Any unknown/disabled recipient or
database failure rolls back the delivery. Success is returned only after commit,
with `synchronous_commit` explicitly enabled. A lost commit acknowledgement can
still leave committed rows; retrying can create duplicates.

Provisioning remains an administrator operation. Addresses are exact keys: the
future SMTP/account layer must agree on address normalization before lookup.
Account identifiers are scoped by tenant. `Mailbox` identities must come from
trusted authentication, never from an unverified HTTP identifier. Read and list
queries include both identifiers, with transaction-local PostgreSQL row security
as defense against missing query filters. No scope means no visible rows. Scope
settings expire at transaction completion, including on rollback. A compromised
runtime credential can choose another scope; RLS is not protection against an
application or database credential compromise.

Limits are 10 MiB per message, 100 supplied recipients, and 20 MiB of raw bytes
across deduplicated recipient copies per transaction. List pages contain at most
100 summaries and use a descending message-ID cursor. Single-message reads are
bounded by the stored size constraint. These are per-operation limits, not tenant
storage quotas or network concurrency limits. Accounts and quotas need their own
authenticated management boundary before wider deployment.

The mailbox migration runs under the existing migration transaction and lock.
It preserves the foundation marker and adds schema marker 2; readiness requires
marker 2. Runtime cannot create accounts or update/delete stored messages. No new
Rust dependencies, images, external assets, or license selections were introduced.

## TDD and checks

The initial public Rust storage tests failed with unresolved `justobox_server`
because the library did not exist. Implementation added the library, transactional
storage, row-security migration, and a test-only Compose runner. The first Docker
attempt exposed that the runner started before fixture provisioning; a Compose
profile now reserves it for explicit invocation after setup.

Direct review found that readiness still accepted a foundation-only schema. The
regression failed with `200 != 503` after removing mailbox marker 2. Readiness now
requires that marker, and migrations restore it atomically.

Run `cargo test --locked --test deployment -- --ignored --test-threads=2` for the full database-backed checks.
The fixture supplies accounts, runs the ignored Rust database tests explicitly,
and owns its isolated Compose project, disposable volume, and credentials.
Backup checks use a consistent `pg_dump` data snapshot and restore it transactionally
into a separate, freshly migrated instance; compare complete raw bytes, identifiers,
and row counts. This is test evidence for the schema's restore behavior, not a
production backup service or a complete backup runbook.

## Direct security and simplicity reviews

Security and simplicity skills were unavailable; both reviews were performed
directly. The new trust boundary is the internal trusted mailbox identity and
recipient directory. Queries use bound parameters, explicit tenant/account
filters, and transaction-local RLS. Runtime sees recipient routing data but cannot
provision accounts. Credentials retain their existing process-scoped mounts;
test containers receive only the runtime secret. Message bodies and attachments
have no network route. Resource limits bound each delivery/read, and failed
deliveries roll back without retaining a mailbox scope. Database restoration
uses a separate disposable project and never rewrites the source database.

The simplicity pass retained one crate, one runtime role, one database and one
message row per recipient. There is no separate attachment/blob store, queue,
cache, connection pool, or authentication abstraction ahead of demonstrated need.
Test-only Compose configuration reuses the existing reviewed builder image.

## Final verification

The complete Python suite passed 25 cases with one Unix-only permission case
skipped on Windows. The Docker storage runner passed all 10 Rust database cases,
including a 10 MiB binary message, cross-tenant recipient copies, unknown and
disabled recipients, rollback, byte/fanout bounds, pagination, and identifier
isolation. Seven HTTP boundary tests passed in the Docker build. Clippy passed
for all targets with warnings denied; Rust formatting, Ruff complexity checks,
and Python formatting checks passed. The unchanged 91-crate license inventory
was verified in the Docker build.

Container replacement preserved committed bytes. A separate, empty migrated
instance restored the mailbox data snapshot with identical IDs, bytes, and row
counts, and the runtime role could read its scoped message. All test projects,
disposable volumes, and temporary credential directories were cleaned up.
Final direct security and simplicity reviews found no further changes needed
within this internal storage scope.

The subsequent [SMTP step](smtp.md) adds crash tests around the
commit/acknowledgement boundary and raises the recipient budget from 20 to 100
while preserving the byte budget. The initial container replacement and rollback
checks above alone did not demonstrate those crash scenarios. Authentication,
tenant-authorized API reads, backup operations, and MIME attachment access must
be verified at their future public boundaries.
