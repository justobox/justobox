# Local message bodies and attachments

The IDs returned by [JMAP metadata reads](jmap.md) identify messages at two local
read endpoints. Both require the same operator-issued bearer credential as
`GET /account`; they are not browser login or standard JMAP download URLs.
Tenant and account scope always come from authentication. Knowing a message or
part ID grants no access.

`GET /messages/{messageId}/body` returns JSON:

```json
{
  "text": "Hello!",
  "html": "<pre>Hello!</pre>",
  "attachments": [
    {
      "id": "2",
      "name": "report.bin",
      "size": 6,
      "downloadUrl": "/messages/105/attachments/2"
    }
  ]
}
```

Part IDs are local to immutable raw messages. Use returned URLs instead of
constructing them from filenames. Names are untrusted display text, may be null,
and have controls removed and length capped at 255 characters. Use text binding
to display them in the future UI.

`GET /messages/{messageId}/attachments/{partId}` returns decoded attachment
bytes, preserving original charset octets for text attachments. Body parts cannot
be downloaded through this route. Downloads always use `application/octet-stream`,
`Content-Disposition: attachment` with a fixed `attachment.bin` filename,
`X-Content-Type-Options: nosniff`, and a restrictive sandbox CSP. Original names
stay out of headers. There is no inline rendering, remote-content proxy, archive
expansion, range support, or public/shared URL. Opening downloaded files in other
applications is outside this boundary.

Attached messages (`message/*`) and `multipart/digest` are unsupported in this
initial extraction subset. They return 422 before parsing; this prevents encoded
attachments from hiding arbitrary nested structure from the raw-input budget.
This conservative precheck inspects values after every colon, including body
text such as `Note: message/rfc822`. Such text can therefore also return 422.
Stored raw mail and metadata remain available.

## HTML policy

Plain text is preferred. HTML-only mail is converted to text by the MIME library,
discarding markup, scripts, styles, images, and active links. The `html` field is
generated exclusively from that text: escape ampersands, angle brackets, and
quotes, then enclose it in `<pre>`. This conservative sanitization preserves
readable content without rich formatting. Original email markup and Alpine.js
directives never enter application markup. Entities resembling tags are escaped
again. Remote content is disabled; the server never fetches message URLs. A rich
HTML view needs a separately reviewed sanitizer and browser containment tests.

## Bounds and failures

Reads use the runtime role and forced mailbox row policies. SQL fetches at most
1 MiB plus one byte, rejecting large messages before loading their full bytes.
Parsing and decoding occur after authorization. Initial extraction limits are:

- Raw input: 1 MiB; at most 4096 physical lines and 256 colon bytes.
  This conservative count includes body text, bounding header candidates and
  possible nested messages before entering the library parser.
- Parsed structure: 64 parts total, multipart nesting depth 8, and aggregate
  decoded part sizes of 1 MiB.
- Returned body text: 128 KiB of UTF-8 including separators. Escaped HTML and
  JSON have a fixed expansion bound from that text budget.

Extraction limits are below SMTP's 10 MiB storage limit. Delivery still preserves
exact raw bytes; metadata remains available when extraction exceeds its limits.
Larger extraction budgets need memory/CPU measurements with four HTTP workers and
the container memory cap. The library makes a bounded best effort on damaged
MIME; decoding errors, unparseable input, and exceeded budgets return generic
HTTP 422 without content. Not every syntactically damaged message is rejected.

Missing, expired, revoked, and suspended credentials return 401. Missing/foreign
messages, invalid IDs, unknown attachments, and body-part download attempts
return 404. Database/authentication failures return 503; reads recover after
PostgreSQL returns. Authorization is checked on every request; revocation cannot
retract already authorized in-flight reads. Responses use `Cache-Control:
no-store`; content and credentials do not enter diagnostic logs.

## Verification

The initial red command was
`cargo test --locked --test deployment mime::when_mime_mail_is_delivered -- --ignored --test-threads=1`.
SMTP accepted the message, then the body assertion failed with HTTP 404 instead
of 200. Rust deployment cases cover text, exact binary/legacy-text attachments,
same/across-tenant isolation, revocation/suspension, database recovery, unsafe
HTML, invalid IDs, and oversized/malformed messages. Local MIME cases cover
structure budgets, escaping, and quoted-printable attachment bytes.

Direct security review found that encoded `message/rfc822` could conceal arbitrary
unencoded nesting from raw line limits, before the library returned a structure
to validate. The local regression
`cargo test --locked --test mime when_nested_messages_hide_structure` failed
against the original wrapper. A security reviewer then found that malformed
boundaries glued to a `Content-Type` field bypassed the line-based precheck.
`cargo test --locked --test mime when_a_malformed_boundary_glues` reproduced it.
The preflight now inspects the value after every bounded raw colon with the
library's content-type parser. Every real header value follows a colon, including
headers after lenient boundary matches, so attached-message/digest expansion is
rejected before full parsing. All seven local MIME cases pass after this fix.

Final stable-source verification passed all 26 affected deployment cases (seven
authentication, 11 JMAP, eight MIME), using isolated Compose projects and disposable
volumes. The command was
`cargo test --locked --target-dir target/mime-final --test deployment -- --ignored --test-threads=2 --skip smtp:: --skip recovery::`.
All 21 active local Rust checks passed (11 HTTP, seven MIME, three readiness
fixture checks). The storage/container-replacement regression also passed,
including all 10 retained PostgreSQL mailbox tests. Formatting and all-target
Clippy with warnings denied passed. Python automation passed its 16-case suite
with one Unix-mode check skipped on Windows; Ruff and the 103-crate notice gate
passed.

Specialized security/simplicity skills were unavailable. Direct passes checked
credential scope, forced row policies, input/decoding/output bounds, inert HTML,
download headers, logs, outage recovery, and the absence of new services or
duplicated mailbox state. Independent code and security reviewers inspected
the changes separately. Both reviewed the malformed-boundary correction,
independently reran all seven MIME cases, and closed with no remaining actionable
findings.

Early container runs were interrupted by host disk exhaustion and an unresponsive
Docker engine. Task-generated build artifacts and interrupted disposable test
projects were cleaned, and Docker recovered through a user-authorized restart.
The complete 26-case run above passed afterward; interrupted runs are not counted
as verification. The later [browser inbox increment](browser-inbox.md) adds
password/session access to these routes; general JMAP MIME/client support remains work.
