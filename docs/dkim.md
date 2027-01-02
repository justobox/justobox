# Outbound DKIM signing

This stage 3 increment optionally signs each relay-bound copy with RSA-SHA256, using relaxed header and simple body canonicalization from [RFC 6376](https://www.rfc-editor.org/rfc/rfc6376.html) and the key requirements in [RFC 8301](https://www.rfc-editor.org/rfc/rfc8301.html). Signing is separate from TLS authentication to the relay. The relay must preserve the signed headers and body; adding a footer or re-encoding the message can invalidate DKIM.

The existing sender token still authorizes every dispatch. The signing domain is exactly that sender's domain; there is no caller-selected signing domain. Possession of the domain key is operator authority: do not expose it to tenants or use one tenant's key for another tenant. A worker serves one account.

## Generate a key and publish its DNS record

Generate an independent **unencrypted RSA PKCS8 PEM** key with an operator's OpenSSL installation. Never deploy the repository's public test keys or reuse a TLS key. Justobox accepts 2048-4096 bit RSA keys, at most 16 KiB. Protect the private directory and file, and make the key readable by the container's UID 10001.

```bash
umask 077
mkdir -p .secrets/dkim
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 \
  -out .secrets/dkim/nov2026.pem
export JUSTOBOX_OUTBOUND_SENDER=person@example.org
export JUSTOBOX_DKIM_SELECTOR=nov2026
export JUSTOBOX_DKIM_KEY_FILE="$PWD/.secrets/dkim/nov2026.pem"
cargo run --locked --bin justobox-server -- dkim-record
```

The command needs no database or relay credentials. It prints the full DNS owner and one TXT record with quoted chunks of at most 240 bytes, for example `nov2026._domainkey.example.org. IN TXT (...)`. Adjacent chunks are parts of **one** TXT record. For a DNS provider's form, enter the owner and concatenate the quoted contents into one value, without the zone-file parentheses or quotes. Publish only that public record, never the PEM file. An invalid sender, selector or key exits unsuccessfully, prints no record, and reports configuration requirements without printing secret bytes or the supplied path.

Selectors are DNS labels or dot-separated DNS labels, at most 63 characters in total; the full lookup name must fit the DNS length limit. Sender domains follow the existing ASCII submission address rules; internationalized names must use their ASCII representation. The record contains the DER RSA public key in a SubjectPublicKeyInfo wrapper, encoded in base64, following RFC 6376 appendix C and deployed verifier conventions. Its section 3.6.1 describes the inner PKCS#1 type inconsistently with that appendix; see [erratum 3017](https://www.rfc-editor.org/errata/eid3017).

Verify publication with your authoritative DNS service and a separate recursive resolver before enabling signing. The operator command below checks the published key through a selected resolver. For server-generated keys, see [managed selectors](#managed-selectors-on-a-standalone-host).

## Check the published DNS key

With the same sender, selector and key settings as `dkim-record`, select a trusted recursive resolver by literal IP and port, then run:

```bash
export JUSTOBOX_DNS_SERVER=1.1.1.1:53
cargo run --locked --bin justobox-server -- dkim-check
```

Use your organization's trusted resolver when appropriate; Justobox supplies no default and does not read OS search domains or silently switch resolvers. IPv6 uses `[address]:53`. The resolver must accept **DNS over TCP** at the supplied port. Queries use the absolute `selector._domainkey.domain.` name, follow CNAME aliases, and concatenate the character strings within each TXT record. They do not concatenate separate records. No database or relay credentials are needed; only the public DNS name leaves the process. Private key bytes stay local. Only Internet-class TXT answers at the requested owner or terminal CNAME target are considered. Unrelated records cannot validate the key or create ambiguity; conflicting, cyclic or overlong alias chains fail closed.

Exit status zero means exactly one TXT key record matches the configured key and permits RSA-SHA256 signing for email, without DKIM test mode. It prints the owner and resolver. Optional `v`, `k`, hash/service tags, ASCII space/tab folding within the public key, and unknown extension tags are supported. A present `v` must be first and equal `DKIM1`. Duplicate tags, revoked/empty keys, malformed tags/base64, unsupported algorithms and incompatible restrictions fail closed. For this setup check, the decoded public key must match `dkim-record` output exactly; this command is not a general inbound DKIM verifier.

A failure exits nonzero, prints no success output, and provides recovery guidance:

| Result | Operator action |
| --- | --- |
| No TXT record / NXDOMAIN | Publish `dkim-record` output and retry after DNS caches expire. |
| Multiple TXT records | Retain exactly one key record for this selector; join TXT chunks within that record. |
| Wrong key | Check the selector/key configuration and publish its current public record; allow caches to expire. |
| Invalid, revoked, test-mode or restricted record | Publish the unmodified generated record; do not enable production signing with a revoked/test key. |
| Lookup failure | Check TCP reachability, resolver health and DNS configuration, then retry. |
| Response exceeds limits | Publish one bounded TXT record. |

Lookups have a five-second overall deadline, two seconds per request, and one attempt per query. Each record is limited to 4096 bytes and at most 16 TXT records are collected before validation rejects anything other than one. DNS messages are parsed by the reviewed Hickory library; a TCP DNS frame is bounded by its 16-bit length. Untrusted DNS values, secret paths and private bytes are never printed in failure diagnostics.

This is a **single resolver observation**, without DNSSEC validation or encrypted DNS transport. It does not prove global propagation, authoritative consistency, SPF/DMARC configuration or provider acceptance. Repeat against an independent trusted resolver and check authoritative publication separately. The command does not change configuration, enable signing, rotate keys or pause the worker. Run it before enabling a new selector and again during rotation; the existing worker still loads its configured key only at startup.

## Enable signing

Configure the [relay worker](outbound.md) and export `JUSTOBOX_DKIM_SELECTOR` and `JUSTOBOX_DKIM_KEY_FILE`. If the old `outbound` service is running, stop and remove it before starting `outbound-dkim` for the same sender. Earlier Compose setups used `outbound` for both signed and unsigned relay.

```bash
docker compose --profile outbound stop outbound
docker compose --profile outbound rm -f outbound
docker compose --profile outbound-dkim up --build -d
```

Choose one relay profile per sender. The signed profile mounts the key as a read-only Compose secret. When running the binary directly, supply both `JUSTOBOX_DKIM_SELECTOR` and `JUSTOBOX_DKIM_KEY_FILE` to enable signing. Supplying just one, an empty value, an invalid selector, an unreadable/oversized key, an encrypted key or an unsupported key stops worker startup. It never silently falls back to unsigned delivery.

The worker loads the key and selector at startup; **restart/recreate the worker** after configuration or key changes. Every attempt creates a signature on the transmitted copy. Stored MIME, local copies and queue bytes stay unchanged. Retries after lost acknowledgements may deliver duplicate signed messages, just as with unsigned relay delivery. Send delay, cancellation, scope checks, expiry and per-recipient retry state retain their existing semantics.

Signing retains the [strict outbound MIME subset](outbound.md#envelope-and-message-policy) and additionally limits messages to 128 headers and field names to 64 bytes. Unsupported messages fail locally with 550. A temporary cryptographic signing failure records a durable retry; it never transmits unsigned mail. All present headers except Received, Return-Path, Authentication-Results and existing DKIM-Signature fields are signed, including repeated fields. Additional `h=` entries protect against injection of extra signed fields, and of important absent fields such as Subject, To and Reply-To. The body hash covers the complete body under simple canonicalization, without an `l=` truncation allowance.

## Rotate and recover

1. Generate a new independent key under a **new selector** and run `dkim-record` with that selector/key. Publish the new record alongside the old one and verify its visibility before changing the worker.
2. Change the key path and selector together, then recreate the worker with `up --build -d --force-recreate outbound`. Send to an independent provider and inspect its authentication results for the new selector and domain.
3. Keep the old public record while old signatures may still be checked. Allow for DNS caches, Justobox's 48-hour retry window, relay/provider queues and delayed verification. Select a retention interval with the relay operator; Justobox cannot infer a universal safe deletion deadline. Never replace a key under a selector still used by in-flight mail.

If a new configuration fails, run `dkim-record` to check its inputs, correct the permissions/format, and recreate the worker. Queued mail remains durable and is subject to normal expiry when dispatch resumes. To roll back, restore the old key/selector pair only while the old key remains trusted and its DNS record is published. For compromise, stop the worker, revoke the old selector in DNS and rotate; do not restore the compromised key. DNS caching prevents instant global revocation. Removing both DKIM settings deliberately disables signing; do this only as an explicit operator decision.

## Verification

### DNS publication checks

The first five public CLI checks failed because `dkim-check` was unavailable, after correcting a test-fixture type error. A later self-review regression reproduced acceptance of repeated trailing semicolons before the parser was corrected to permit only one optional final delimiter.

Sixteen Rust CLI cases use an independent loopback TCP DNS fixture, without public DNS, database credentials or production data. They cover split TXT strings, CNAME publication, optional tags and key whitespace, missing/duplicate records, wrong/revoked/restricted keys, malformed tags and DNS, response bounds, resolver failure/deadline, and sanitized operator-input diagnostics. Review regressions also cover malformed hash/service/flag lists, unrelated matching keys injected alongside a revoked queried key, unrelated TXT ambiguity, and non-Internet-class records. Existing signer and record-output tests retain their coverage. The dependency gate adds tests for Unicode-only grants, combined MIT/Apache obligations, legacy MIT alternatives and exact-release supplemental notices; see the [dependency review](dkim-dns-dependencies.md).

Security and simplicity skills were unavailable. Direct self-review checked explicit resolver selection, public-only queries, bounded input/work/deadlines, key matching and restrictions, static failure diagnostics and reuse of the existing signer and Tokio runtime dependency. No application or queue state is changed. Final verification and independent review status are recorded below for this increment.

Independent review identified malformed known restriction lists and insufficient DNS owner/class filtering. Public CLI regressions first reproduced acceptance of `h=sha256:` and success based on an unrelated owner's key, plus false ambiguity from an unrelated TXT record. Parsing now validates every known-list token while retaining valid extension tokens. DNS extraction retains and validates the CNAME chain and selects only Internet-class TXT answers at its terminal owner. The same reviewer rechecked both fixes and the added alias fixtures; final code, security and simplicity review closed with no unresolved actionable findings.

Final verification passed:

```bash
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
python3 -m unittest discover -s tests -v
ruff check scripts tests
ruff format --check scripts tests
python3 scripts/review_dependencies.py
docker build -t justobox-dkim-verification-review .
git diff --check
```

The final native suite passed all **57 active Rust checks**, including 16 DNS cases; 127 database/deployment checks remained explicitly ignored. Python passed 21 cases with one Unix-permissions case skipped on Windows. Complexity and format checks passed. The Linux image build on the final production code passed all 54 then-active checks, all-target Clippy, release compilation and the 205-crate notice gate. Three alias fixture cases were added afterward and passed in the final native run and independent review. The unrelated ignored Compose suite was not rerun; no live DNS or independent mail provider was exercised.

### Original signing increment

The DNS command initially failed as unknown. The first signer acceptance test then failed because signing was unavailable. Both isolated worker tests failed before integration: configured mail left unsigned and partial configuration did not stop dispatch. These are behavioral red results, separate from an earlier test-module path correction.

The local Rust acceptance verifier independently reconstructs canonical headers, selects repeated and missing `h=` fields, checks the complete body hash, and verifies RSA using the published public key. Cases include modified/injected headers, appended/changed bodies, empty bodies, repeated fields, key/selector rotation, rejection of a 1024-bit key, 4096-bit signatures, and bounded headers. Fixture keys are generated test material, publicly committed and unsafe for use outside tests. No external signing/verifying tool is required at test runtime.

Independent code and security reviews both found that bare PKCS#1 DNS key output was incompatible with deployed SPKI verifiers. A Rust CLI regression failed against an independently OpenSSL-exported public-key fixture before the SPKI wrapper was added; it now passes. The test verifier independently parses that wrapper, without sharing production encoding code. The public fixture is a test artifact; OpenSSL is not required when running these tests.

Final verification on the stable implementation passed:

```bash
cargo test --locked
cargo test --locked --test deployment outbound:: -- --ignored --test-threads=2
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
python3 scripts/review_dependencies.py
git diff --check
```

The ordinary run passed all **41 active local Rust checks**, including eight DKIM cases. The isolated outbound run passed **all 26 cases**, including the four new DKIM worker cases, with zero failures. An intermediate run overlapped test and review corrections and failed during image builds; it is not the final acceptance run. A later complete run on unchanged code supplied the evidence above. Full combined Compose configuration validation also passed. The license gate reviewed the unchanged 145-crate inventory. No Python automation changed.

Security and simplicity skills were unavailable; direct self-review checked sender/domain authority, signature/header/body integrity, private-key input bounds, secret diagnostics, startup failure, retry/expiry behavior and reuse of existing Rust TLS/crypto/queue infrastructure without another service. Independent code and security re-reviews closed the SPKI finding with no unresolved actionable findings; both reran all eight DKIM cases and all-target Clippy. The code reviewer also confirmed the public fixture matches a fresh OpenSSL export.

The full unrelated ignored deployment suite was not rerun. Real DNS publication, provider acceptance, managed rotation and automated TLS renewal are not demonstrated by these local checks.

## Managed selectors on a standalone host

Use a private directory on a local filesystem, owned by the outbound service account with mode 0700 on Unix. Set JUSTOBOX_DKIM_GENERATIONS to that directory and JUSTOBOX_OUTBOUND_SENDER to the sender address. Run the operator commands under that service account and put the host OpenSSL executable on its trusted PATH. Use a separate directory for each sender domain. The existing Compose outbound-dkim profile uses the manual key configuration above.

1. Run justobox-server dkim-prepare with a fresh selector such as s2027. Justobox generates a 2048-bit RSA key and prints the public TXT record. Publish the record at the name shown. To recover the public record later, use dkim-record with the same selector.
2. Set JUSTOBOX_DNS_SERVER to two independently operated trusted resolver endpoints, separated by a comma. Run justobox-server dkim-check with the selector to check the published key. Activation checks both resolvers again. Their answers cover only those observations.
3. Run justobox-server dkim-activate with the selector. Configure the standalone worker with the same directory and sender. After initial activation, start the worker. On rotation, a running worker adopts the new key before its next delivery attempt. Use dkim-status to inspect the active selector and publication observations.
4. Keep the prior DNS record published while retries, relay queues, or delayed verification may rely on it. Run dkim-retire with the prior selector when rollback is no longer needed. Retirement retains the key file and leaves DNS publication under operator control. For a trusted previous selector, rollback uses dkim-activate and a fresh DNS check. If a key is compromised, stop dispatch, revoke its DNS record, and activate a fresh selector before restarting.

Back up the private directory securely. The worker refuses to send when it cannot read the active key. Keep manual and managed signing settings mutually exclusive.
