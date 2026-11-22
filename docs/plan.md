# Julim implementation plan

Build a self-hosted Rust mail, calendar, and drive suite in one repository. Use the same product artifacts for our hosted service. Implement the application servers ourselves. Use PostgreSQL for transactional storage and reviewed libraries for cryptography, TLS, database access, and parsing.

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
