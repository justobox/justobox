# Next three implementation increments: Internet mail operations

This records the original stage 3 design and subsequent implementation progress.
For current certificate tooling and remaining staging verification, see
[managed certificate progress](#managed-certificate-implementation-progress).
Continue stage 3 of the [implementation plan](plan.md) before calendar, drive,
SSO, or processing rules.

## Baseline and design assessment

At the time of this design, the Rust/PostgreSQL architecture provided atomic submission,
per-recipient relay retries, cancellation before dispatch, optional DKIM signing,
and a bounded DNS publication check. Reuse these boundaries; do not add a broker,
blob store, second delivery queue, or direct MX transport for these increments.

Evidence and implementation entry points:

- [Submission contract](submission.md) and
  [listener](../crates/server/src/smtp/submission.rs): implicit TLS and bearer AUTH;
  the initial listener read certificates only at startup and allocated files
  before checking their size. The managed implementation now bounds those reads.
- [Relay contract](outbound.md) and
  [relay modules](../crates/server/src/smtp/relay): account-specific workers,
  durable retries, verified relay TLS, and possible duplicate delivery after a
  lost acknowledgement.
- [DKIM contract](dkim.md) and
  [DNS checks](../crates/server/src/smtp/relay/dkim/dns.rs): explicit resolver,
  bounded publication validation, operator-managed private keys.
- [Deployment harness](../crates/server/tests/deployment.rs): Rust protocol and
  database fixtures with isolated Compose projects and disposable volumes.

The relay documentation links to the `dkim-check` command. A DNS match is one resolver observation, not global propagation or provider
acceptance. Likewise, outbound relay success does not establish Internet inbound
readiness: the local receiver must remain private until its public ingress,
transport policy, abuse controls, and domain routing are designed and tested.

## 1. Managed certificate installation and renewal

### Outcome and scope

An operator can install and renew a certificate without interrupting accepted
mail or manually replacing the submission container. Establish this boundary
before building a broader Internet setup wizard. Keep existing manual certificate
configuration working. Browser HTTPS is a separate consumer: document its TLS
termination and secure-origin configuration before any public browser rollout.

### Architecture

Extract bounded PEM loading and validation from the submission listener into a
small Rust certificate module. Represent a validated certificate/key pair as an
immutable generation. New connections obtain the active generation; existing
connections finish with the generation they started with. Validate identity,
key matching, chain syntax, validity dates, and configured hostname before
activation. Bound file bytes before allocation and parsing.

Use an operator-only Rust installation command and a private generation directory.
Write and sync a complete generation, then atomically replace an active manifest;
never update certificate and key independently. A bounded periodic reload reads
the manifest and swaps the validated TLS configuration. Invalid renewal retains
the last valid generation and exposes a sanitized error. At expiry, refuse new
TLS sessions rather than serving an expired certificate. No plaintext fallback.

Keep ACME issuance outside the mail runtime initially: integrate one reviewed,
pinned external ACME client using its renewal hook to call the installer. Select
the client and challenge method before adding dependencies. Prefer a method that
requires no DNS API secret; if DNS validation is necessary, use a narrowly scoped
secret available only to the issuer. Neither issuer nor runtime needs Docker
socket access. Review exact client/image licenses and redistribution notices.

### Delivery slices and acceptance

1. Write a Rust TLS-handshake regression proving a renewed generation is not
   observed by the current startup-only listener. Record its behavioral failure.
2. Extract loading and add atomic installation/reload. Test mismatched keys,
   oversized files, wrong names, expiration, truncated writes, symlinks/path
   escape, concurrent handshakes, and process restart after installation.
3. Exercise an issuance/renewal hook against a disposable staging fixture, then
   document scheduled renewal, expiry alerts, ownership, backup, and recovery.

Status exposes generation, expiry, last successful reload, and a bounded error
category only through an operator boundary. Keep keys, paths, and ACME credentials
out of public health responses and logs. Completion requires a successful renewal
and failed-renewal recovery demonstration; local reload tests alone are insufficient.

## 2. Guided DKIM key lifecycle

### Outcome and scope

Guide an operator through generating, publishing, checking, activating, and
retiring a selector. Reuse `dkim-record` and `dkim-check`; do not silently enable
signing on generation or automatically edit arbitrary DNS zones.

### Architecture and state

Add an operator-only Rust lifecycle command backed by a private per-sender-domain
manifest and immutable key files. For the current one-account worker, bind every
operation to its configured sender and domain; shared multi-account domain
administration remains deferred. Reject arbitrary filesystem paths and selector
reuse. Private keys stay outside PostgreSQL and browser responses.

Use states `prepared -> publication-observed -> active -> retiring -> retired`.
Record selector, public-key fingerprint, generation, observation time/resolver,
and activation time. Keep publication observations distinct from authorization
to activate. Require an explicit activation command after checks through two
operator-selected independent resolvers; recheck at activation. This reduces
configuration mistakes but does not prove global DNS propagation.

Activate a complete selector/key generation atomically, reusing the certificate
installation pattern only where it actually fits. The worker validates and adopts
the generation at an attempt boundary; an in-flight attempt retains its snapshot.
Never fall back to unsigned transmission after an activation or signing error.
Crash recovery reads the last complete manifest. Permit rollback only to a trusted,
still-published key. Compromise recovery stops dispatch and requires a fresh key.

Keep old public records for an operator-defined interval covering Justobox retries,
relay queues, caches, and delayed verification. Show retirement guidance rather
than inventing a universal deletion deadline. Retirement of a local key and removal
of its DNS record are separate operations; do not auto-delete either initially.

### Delivery slices and acceptance

1. Start with a failing public CLI case for preparing a new selector without
   changing the active signer; add key generation and bounded manifest parsing.
2. Add publication observations and explicit activation. Cover wrong/revoked keys,
   resolver outage, stale observations, selector collision, denied file access,
   and accidental cross-domain activation.
3. Extend isolated relay tests: activate a new selector, interrupt activation,
   restart, rotate during retries, and verify signatures independently. Prove
   failure keeps queued mail durable and cannot produce unsigned delivery.

Completion includes a documented rotation and compromise drill, sanitized CLI
output, and no secret exposure in status, logs, or test artifacts. Preserve the
existing raw MIME and queue bytes throughout signing and rotation.

## 3. Controlled provider acceptance and operational recovery

### Outcome and prerequisites

Demonstrate the supported relay-based deployment with a controlled domain and
independent providers. Separate reproducible local checks from opt-in external
evidence. Do not call stage 3 complete while public inbound delivery, abuse
limits, failure visibility, or DNS authentication remains unverified.

### Architecture and design decisions

Add an operator-facing Rust preflight/report command that composes existing
certificate and DKIM checks with explicit deployment inputs. Report each check
as passed, failed, or not tested, including timestamp and relevant public domain.
Check declared SPF/DMARC policy and alignment expectations without claiming a
TXT lookup proves delivery. The relay operator owns downstream IP reputation and
reverse DNS; direct MX delivery would require a separate routing/security design.

Keep outbound submission isolated from unauthenticated inbound traffic. Before
external inbound trials, choose and document the supported port-25 ingress and
STARTTLS policy, explicit hosted-domain ownership/routing, connection/recipient
limits, aggregate abuse quotas, and overload behavior. Reuse durable mailbox
acceptance; never acknowledge mail before commit. Do not expose the current
local-only receiver as a shortcut. If these boundaries require substantial work,
split them into a prerequisite implementation increment and retain a clearly
outbound-only acceptance report meanwhile.

Expose account-scoped queue outcomes through an authenticated operator boundary,
using existing durable recipient state. Define retry eligibility and idempotency
before adding manual retry controls; permanent failures must be visible without
creating duplicate jobs. Do not add automatic failure bounces until null-sender,
loop prevention, and backscatter policy are specified. Keep received message
Authentication-Results untrusted; test reports must identify the actual receiving
provider evidence rather than trusting arbitrary stored headers.

### Delivery slices and acceptance

1. Add failing Rust preflight cases using local DNS/TLS/SMTP fixtures for missing
   records, mismatched names, untrusted certificates, and incomplete checks.
2. Extend isolated deployment cases for restart with pending mail, partial
   recipient failure, lost acknowledgement, cancellation/dispatch races,
   revoked sender, queue saturation, and backup restoration. Preserve existing
   retry semantics and explicitly report possible duplicate external delivery.
3. Run opt-in exchanges with at least two independent providers using disposable
   accounts and operator-supplied secrets. Record receiver-observed DKIM/SPF/DMARC
   results and message identifiers, redact personal data, and test renewal and
   rotation during queued delivery. Test inbound only after its prerequisites pass.

External tests must never run in ordinary CI or use production mailbox data.
Provider credentials, domains, relay permissions, and any port-25 restrictions
are deployment prerequisites, not assumptions that fixture tests can validate.

## Common completion gates and order

Implement steps 1, 2, then 3. Certificate and DKIM primitives can be independently
tested, but operational acceptance depends on both. Each increment follows
`challenge-tdd-review`: smallest failing public-boundary Rust test, recorded red
result, minimal implementation, affected regression checks, then simplification.
Use one persistent reviewer for code, security, simplicity, and re-reviews.

Run formatting, all-target Clippy with warnings denied, local Rust checks, and
affected isolated Compose suites. Run Python tests and configured complexity
checks when automation changes. Review new direct/transitive dependencies and
image/tool components under [license policy](licenses.md). Do not suppress
complexity limits or move application acceptance behavior into deployment scripts.

Update the relevant contracts, operator recovery instructions, and
[roadmap](plan.md) with actual evidence after each increment. Preserve current
loopback defaults. Public deployment, external tests, and DNS changes require
specific deployment authorization; this planning document performs none of them.

## Validation of this plan

Checked against the existing roadmap, submission listener, relay and DKIM
contracts, Compose submission configuration, and Rust fixture layout. The design
keeps existing tenant/account authorization, bounded parsing, durable queue state,
and private secret boundaries. No runtime code, dependencies, or deployment
configuration changes here; TDD and implementation reviewer gates are not
applicable to this planning-only edit. Security and simplicity skills were not
available; direct assessment is reflected in the boundaries and failure cases above.

## Managed certificate implementation progress

The local Rust handshake regression reproduced the startup-only behavior.
The managed listener and installer now have local coverage for renewal during
an existing session, restart, mismatched keys, and rejected hostnames. The
[submission contract](submission.md#managed-certificates) describes the
operator configuration and recovery procedure. Keep the stage 3 renewal item
open pending ACME client selection, scheduled issuance and the staging drill.

The next local slice adds `certificate-status`, a private listener observation
with loaded generation, leaf expiry, successful load time, freshness and bounded
reload errors. Nonzero exit supports operator monitoring for impending expiry,
invalid chains, rejected renewals or stale/missing observations. Alert routing
must be configured externally; Justobox does not send notifications. See the
[operator status contract](submission.md#operator-status-and-expiry-alerts).

TDD evidence: `cargo test --locked --test submission operator_status_reports --
--nocapture` first failed with `missing status: ready` against the existing
listener. After implementation, local CLI checks cover generation adoption,
failed-renewal recovery, expiry warnings, stale observations and bounded,
sanitized output. No dependencies, issuer tools or public deployment were added.
Verification passed: all 64 ordinary Rust checks (including 11 submission checks),
formatting, all-target Clippy with warnings denied and diff whitespace checks.
One independent reviewer found no actionable code, security or simplicity issues
and independently reran the three operator-status checks. Docker reported
`Docker Desktop is unable to start`, blocking isolated Compose verification.
The expiry fixtures are self-signed; intermediate-chain integration coverage
remains a limitation. Security and simplicity skills were unavailable; direct
self-review covered the private status boundary, bounded input/output, failure
recovery and retained manual configuration.
The next implementation slice remains a pinned, license-reviewed ACME client
and challenge method, renewal-hook staging fixture, scheduled issuance and
failure recovery. External staging and DNS changes still require explicit
deployment authorization.

Certbot 5.10.0 with webroot HTTP-01 is selected for operator-managed issuance.
The [renewal runbook](acme-renewal.md) documents the deploy hook, scheduler,
failure recovery and disposable staging drill. The local Bash fixture checks
hook wiring and failures. Scheduled issuance and recovery against a real
staging CA remain pending deployment authorization and staging infrastructure.
