# Local JMAP metadata reads

`POST /jmap` accepts the operator-issued bearer credential described in [authentication](authentication.md). It derives tenant and account scope from that credential and uses the existing PostgreSQL mailbox row policies. The caller must supply the authenticated account's string `accountId`; any other account returns `accountNotFound`. Accounts in different tenants may have the same account identifier; tenant scope always comes from authentication.

This is a deliberately partial implementation of the invocation and read shapes in [JMAP Core](https://www.rfc-editor.org/rfc/rfc8620.html) and [JMAP Mail](https://www.rfc-editor.org/rfc/rfc8621.html), intended for local development. It is not yet suitable for general JMAP clients. There is no Session discovery resource or advertised capability document. MIME bodies, attachments, headers, threads, changes, result references, filters, sorting, and mutations remain unsupported within JMAP. The separate local [content endpoints](mime.md) provide bounded MIME bodies and attachment downloads for these message IDs. Unsupported methods return `unknownMethod`; unsupported arguments and properties return `invalidArguments`, rather than silently ignoring them. Request-level protocol errors currently use HTTP 400 with a plain-text body, rather than JMAP problem documents.

Send `Content-Type: application/json` and an explicit `Content-Length`:

```json
{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
  "methodCalls": [
    ["Mailbox/get", {"accountId": "1"}, "folders"],
    ["Email/query", {"accountId": "1", "position": 0, "limit": 100}, "page"]
  ]
}
```

Responses contain `methodResponses` triples with the original invocation tag and a static `sessionState` of `local-read-v1`. Each credential sees one virtual, read-only mailbox named Inbox, ID `inbox`. All its delivered messages belong to that mailbox; no folders, flags, counters, or rights management are stored yet.

| Method | Supported arguments and behavior |
| --- | --- |
| `Mailbox/get` | `accountId`, optional `ids` (omitted/null means Inbox), optional `properties`. Available properties: `id`, `name`, `role`, `parentId`, `sortOrder`, `isSubscribed`. Unknown IDs appear in `notFound`. |
| `Email/query` | `accountId`, optional `position` (default 0, maximum 10000) and `limit` (default/maximum 100). Returns IDs in descending storage-ID order, `queryState`, `position`, and `canCalculateChanges: false`. No total is returned. |
| `Email/get` | `accountId`, required explicit `ids` array, optional `properties`. Available properties: `id`, `size` (raw MIME byte count), `mailboxIds`. Omitted/null properties select these three metadata fields; `id` is always included. Repeated IDs are returned once. Unknown and out-of-scope IDs both appear in `notFound`. |

Use a subsequent request to read IDs from a page:

```json
{
  "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
  "methodCalls": [
    ["Email/get", {"accountId": "1", "ids": ["105"], "properties": ["id", "size", "mailboxIds"]}, "metadata"]
  ]
}
```

Each batch uses one read-only repeatable-read snapshot. Email state is the account's committed message count, sufficient only while runtime messages are immutable and append-only. It detects a late commit with a lower sequence ID; sequence allocation order is not treated as commit order. Introduce a proper version mechanism before adding updates/deletion. Inbox metadata state is static. Pages in separate requests may shift after delivery; compare `queryState` and restart pagination if it changes. This is not a durable synchronization cursor.

Limits: 16 KiB body, 16 method calls, 100 IDs/properties per get, and 255 bytes per supplied ID/property. Existing 8 KiB headers, 1 KiB request line, bounded HTTP workers and database statement/lock timeouts still apply. Header reading and body reading each have a two-second deadline. A body over budget returns 413; unsupported media types return 415. Duplicate length/type/authentication headers, transfer encoding, malformed/incomplete JSON, unsupported capabilities, and invalid invocation envelopes are rejected. Connections close after one request. There is no CORS access. The [browser session flow](browser-inbox.md) also authorizes these methods, requiring the configured exact Origin for cookie POSTs.

Missing, invalid, expired, revoked, or suspended credentials return 401 with `WWW-Authenticate: Bearer`. Database/authentication failures return 503 without content or connection details. Responses use `Cache-Control: no-store`. Authorization is checked for each HTTP request; revocation cannot retract an already authorized in-flight request. Raw mail bytes never enter these JSON responses or logs.

## Verification

The initial public-boundary red run was `python3 -m unittest discover -s tests -p test_jmap.py -v`: all eight initial cases failed with HTTP 400 because bodies were unsupported. That suite passed all 13 cases before migration. These cases now live in the Rust deployment suite, extended with framing, request budgets, selection, and invalid inputs. See [test migration](testing.md) for coverage and current commands. Every case owns an isolated Compose project and removes its disposable volume.

Security and simplicity skills were unavailable. Direct review checked credential-derived scope, existing forced row policies, read-only snapshots, bounded requests/results, safe errors, and the absence of a new service or mutation path. The native Rust deployment suite passed all 54 cases. Independent code and security reviews closed with no remaining actionable findings after correcting transient readiness polling in the Rust fixture; see [verification status](testing.md#evidence-and-review).
