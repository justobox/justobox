# Outbound DKIM signing

This stage 3 increment optionally signs each relay-bound copy with RSA-SHA256,
using relaxed header and simple body canonicalization from
[RFC 6376](https://www.rfc-editor.org/rfc/rfc6376.html) and the key requirements in
[RFC 8301](https://www.rfc-editor.org/rfc/rfc8301.html). Signing is separate from
TLS authentication to the relay. The relay must preserve the signed headers and
body; adding a footer or re-encoding the message can invalidate DKIM.

The existing sender token still authorizes every dispatch. The signing domain
is exactly that sender's domain; there is no caller-selected signing domain.
Possession of the domain key is operator authority: do not expose it to tenants
or use one tenant's key for another tenant. A worker serves one account.

## Generate a key and publish its DNS record

Generate an independent **unencrypted RSA PKCS8 PEM** key with an operator's
OpenSSL installation. Never deploy the repository's public test keys or reuse a
TLS key. Julim accepts 2048-4096 bit RSA keys, at most 16 KiB. Protect the private
directory and file, and make the key readable by the container's UID 10001.

```bash
umask 077
mkdir -p .secrets/dkim
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 \
  -out .secrets/dkim/nov2026.pem
export JULIM_OUTBOUND_SENDER=person@example.org
export JULIM_DKIM_SELECTOR=nov2026
export JULIM_DKIM_KEY_FILE="$PWD/.secrets/dkim/nov2026.pem"
cargo run --locked --bin julim-server -- dkim-record
```

The command needs no database or relay credentials. It prints the full DNS owner
and one TXT record with quoted chunks of at most 240 bytes, for example
`nov2026._domainkey.example.org. IN TXT (...)`. Adjacent chunks are parts of **one**
TXT record. For a DNS provider's form, enter the owner and concatenate the quoted
contents into one value, without the zone-file parentheses or quotes. Publish
only that public record, never the PEM file. An invalid sender, selector or key
exits unsuccessfully, prints no record, and reports configuration requirements
without printing secret bytes or the supplied path.

Selectors are DNS labels or dot-separated DNS labels, at most 63 characters in
total; the full lookup name must fit the DNS length limit. Sender domains follow
the existing ASCII submission address rules; internationalized names must use
their ASCII representation. The record contains the DER RSA public key in a
SubjectPublicKeyInfo wrapper, encoded in base64, following RFC 6376 appendix C
and deployed verifier conventions. Its section 3.6.1 describes the inner PKCS#1
type inconsistently with that appendix; see
[erratum 3017](https://www.rfc-editor.org/errata/eid3017).

Verify publication with your authoritative DNS service and a separate recursive
resolver before enabling signing. Julim does **not** query DNS or claim successful
publication. Automated DNS verification and managed key generation/rotation remain
follow-up increments in the guided DKIM milestone.

## Enable signing

First configure the [relay worker](outbound.md), then include the DKIM override:

```bash
docker compose -f compose.yaml -f compose.outbound.yaml -f compose.dkim.yaml \
  up --build -d
```

The override mounts the key as a read-only Compose secret. Without that override,
the binary enables DKIM only when both `JULIM_DKIM_SELECTOR` and
`JULIM_DKIM_KEY_FILE` are supplied. Supplying just one, an empty value, an invalid
selector, an unreadable/oversized key, an encrypted key or an unsupported key
stops worker startup. It never silently falls back to unsigned delivery.
Ordinary development startup still starts no outbound worker.

The worker loads the key and selector at startup; **restart/recreate the worker**
after configuration or key changes. Every attempt creates a signature on the
transmitted copy. Stored MIME, local copies and queue bytes stay unchanged.
Retries after lost acknowledgements may deliver duplicate signed messages, just
as with unsigned relay delivery. Send delay, cancellation, scope checks, expiry
and per-recipient retry state retain their existing semantics.

Signing retains the [strict outbound MIME subset](outbound.md#envelope-and-message-policy)
and additionally limits messages to 128 headers and field names to 64 bytes.
Unsupported messages fail locally with 550. A temporary cryptographic signing
failure records a durable retry; it never transmits unsigned mail. All present
headers except Received, Return-Path, Authentication-Results and existing
DKIM-Signature fields are signed, including repeated fields. Additional `h=`
entries protect against injection of extra signed fields, and of important absent
fields such as Subject, To and Reply-To. The body hash covers the complete body
under simple canonicalization, without an `l=` truncation allowance.

## Rotate and recover

1. Generate a new independent key under a **new selector** and run `dkim-record`
   with that selector/key. Publish the new record alongside the old one and
   verify its visibility before changing the worker.
2. Change the key path and selector together, then recreate the worker with
   `up --build -d --force-recreate outbound`. Send to an independent provider and
   inspect its authentication results for the new selector and domain.
3. Keep the old public record while old signatures may still be checked. Allow
   for DNS caches, Julim's 48-hour retry window, relay/provider queues and delayed
   verification. Select a retention interval with the relay operator; Julim cannot
   infer a universal safe deletion deadline. Never replace a key under a selector
   still used by in-flight mail.

If a new configuration fails, run `dkim-record` to check its inputs, correct the
permissions/format, and recreate the worker. Queued mail remains durable and is
subject to normal expiry when dispatch resumes. To roll back, restore the old
key/selector pair only while the old key remains trusted and its DNS record is
published. For compromise, stop the worker, revoke the old selector in DNS and
rotate; do not restore the compromised key. DNS caching prevents instant global
revocation. Removing both DKIM settings deliberately disables signing; do this
only as an explicit operator decision.

## Verification

The DNS command initially failed as unknown. The first signer acceptance test
then failed because signing was unavailable. Both isolated worker tests failed
before integration: configured mail left unsigned and partial configuration did
not stop dispatch. These are behavioral red results, separate from an earlier
test-module path correction.

The local Rust acceptance verifier independently reconstructs canonical headers,
selects repeated and missing `h=` fields, checks the complete body hash, and
verifies RSA using the published public key. Cases include modified/injected
headers, appended/changed bodies, empty bodies, repeated fields, key/selector
rotation, rejection of a 1024-bit key, 4096-bit signatures, and bounded headers.
Fixture keys are generated test material, publicly committed and unsafe for use
outside tests. No external signing/verifying tool is required at test runtime.

Independent code and security reviews both found that bare PKCS#1 DNS key output
was incompatible with deployed SPKI verifiers. A Rust CLI regression failed
against an independently OpenSSL-exported public-key fixture before the SPKI
wrapper was added; it now passes. The test verifier independently parses that
wrapper, without sharing production encoding code. The public fixture is a
test artifact; OpenSSL is not required when running these tests.

Final verification on the stable implementation passed:

```bash
cargo test --locked
cargo test --locked --test deployment outbound:: -- --ignored --test-threads=2
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
python3 scripts/review_dependencies.py
git diff --check
```

The ordinary run passed all **41 active local Rust checks**, including eight
DKIM cases. The isolated outbound run passed **all 26 cases**, including the four
new DKIM worker cases, with zero failures. An intermediate run overlapped test
and review corrections and failed during image builds; it is not the final
acceptance run. A later complete run on unchanged code supplied the evidence
above. Full combined Compose configuration validation also passed. The license
gate reviewed the unchanged 145-crate inventory. No Python automation changed.

Security and simplicity skills were unavailable; direct self-review checked
sender/domain authority, signature/header/body integrity, private-key input bounds,
secret diagnostics, startup failure, retry/expiry behavior and reuse of existing
Rust TLS/crypto/queue infrastructure without another service. Independent code
and security re-reviews closed the SPKI finding with no unresolved actionable
findings; both reran all eight DKIM cases and all-target Clippy. The code reviewer
also confirmed the public fixture matches a fresh OpenSSL export.

The full unrelated ignored deployment suite was not rerun. Real DNS publication,
provider acceptance, managed rotation and automated TLS renewal are not
demonstrated by these local checks.
