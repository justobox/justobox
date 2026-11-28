# Foundation implementation evidence

The increment evidence below records its original verification. Application
acceptance tests and their fixtures now live in Rust; see the current
[test commands and migration coverage](testing.md). Python tests cover only
Python automation.

The first implementation round stops at stage 1 of [the plan](plan.md).
Mailbox, calendar, drive, synchronization, encryption/key recovery, and Justobox's
own license remain decisions for the stages that need them. No user content is
stored in this round. Ordinary inbound mail's server readability remains as
described in the plan; no client-side encryption promise is introduced.

## TDD and verification

- The initial Compose acceptance test failed because `compose.yaml` was absent.
- The first Rust process-boundary test failed because the stub server never
  listened. The implementation then passed the HTTP boundary checks.
- Credential CLI tests failed when the startup script was absent, then passed
  after implementation. The scripts were converted from PowerShell to Python 3
  following the user's Unix-style convention; no PowerShell scripts remain.
- License-gate tests failed on the missing Python review module, then passed
  with rejection of missing, unknown, copyleft-only, and incomplete notice evidence.
- Enabling complexity checks caught the original 67-line Rust test and long
  Python database scenario. They were refactored into fixtures and focused
  acceptance-language cases. No lint exemptions were added.
- The first outage probe used a three-second HTTP client timeout, shorter than
  observed Docker DNS resolution plus the two-second database connect timeout.
  The endpoint did return HTTP 503; the test client now allows ten seconds for
  that infrastructure behavior and still caps recovery polling at sixty seconds.

## Security and simplicity review

Security and simplicity skills were unavailable in this session; reviews were
performed directly after passing rounds and again on the final implementation.

The HTTP boundary has four fixed workers, a sixteen-connection queue, a 1024-byte
request-line limit, an 8192-byte header budget, a two-second absolute header deadline, and bounded
writes. Overload closes excess connections. It always closes responses and has
no request body processing, sessions, tenant identifiers, or content routes.
It is a minimal operational endpoint, not a reusable HTTP parser for later APIs.

Secrets are file mounts scoped to each process. Errors do not echo connection
details or credentials. Credential generation uses Python's OS-backed `secrets`,
retains existing passwords, and refuses partial credential sets. The newline
mismatch between shell-read passwords and raw Rust reads is rejected by the
startup helper and covered by a regression test. Restrict directory access and
keep deployment credentials out of source control and the Docker build context.

The database is private and authenticated with SCRAM. Runtime has CONNECT,
schema USAGE, and SELECT on the migrated marker; no table writes, schema CREATE,
database CREATE/TEMP, role creation, or superuser privileges. Bootstrap and
migration privileges are separate. Migrations run atomically under a transaction
advisory lock and can be repeated. Missing roles, schema, wrong secrets, or database
outages cause readiness failure; fresh connections permit automatic recovery.
No tenant authorization exists because no tenant operations exist yet.

First-party Rust forbids unsafe code. Dependencies do use unsafe for OS sockets,
allocation/byte buffers, synchronization, optimized cryptographic operations,
and generated/platform bindings. The inventory identifies affected source files
by count; this is not a proof of memory safety or a full upstream code audit.
The maintained PostgreSQL client handles SCRAM and protocol parsing. No custom
cryptography or database wire protocol was introduced. Transport TLS is deferred
to the planned deployment work; the current private-network assumption is explicit.

The simplicity review retained one Rust crate in a Cargo workspace, one database,
and a one-shot migration invocation of the same binary. Protocol/storage/auth
modules can be split when their behavior exists. No connection pool, readiness
cache, broker, blob store, or generic migration framework is needed yet. The
runtime reuses the reviewed PostgreSQL base, trading image size for avoiding
another base image and its license inventory. Tests share setup through fixtures,
not through hidden ordering requirements.

Final cross-platform verification exposed truncated HTTP responses on Windows
when closing a socket with unread request headers. A failing oversized-header
regression test was added; the server now consumes the bounded header section
before responding. Both the truncation and header-limit cases are covered.

The foundation does not demonstrate backups, crash-durable SMTP acceptance,
tenant isolation, remote TLS, credential rotation, or upgrade rollback. Those
remain explicit acceptance requirements in later stages; container persistence
alone is not backup evidence.

## Final verification

The documented startup command passed the isolated Compose acceptance suite:
container replacement preserved committed data; stopping PostgreSQL returned
HTTP 503; restarting it restored HTTP 200; migrations repeated successfully;
and role privilege assertions passed. All test containers, networks, volumes,
and generated credential directories were removed.

The full Python suite passed 17 cases on Windows before adding the Unix-only
permission case. The five credential cases also passed under Python 3.11 on
Linux, including owner-only directory and file permissions; that platform-specific
case is skipped on Windows. Seven Rust HTTP-boundary tests passed on Windows and in the
Linux Docker build. Clippy passed with warnings denied, and Ruff complexity and
format checks passed. License inventories were regenerated successfully.

Crate notice copies are now generated build artifacts under `target/third-party/crates`,
excluded from version control, and assembled inside the Docker build. Crate and
OS inventories are also generated under `target/third-party/`; the root
`third-party/` directory is excluded from version control. The new destination regression first failed while
notices were still written into `third-party/crates`, then passed after moving
them. Security and simplicity skills remain unavailable; direct review confirmed
unchanged application trust boundaries and required image attribution, without
adding a new service or dependency.

Moving the remaining inventories exposed failing destination tests for both
crate and image exports. Both exporters now create their own ignored output
directories; the Docker image copies only generated build artifacts. Direct
security and simplicity review confirmed that source pins and release notices
are retained without adding dependencies or changing runtime privileges.
