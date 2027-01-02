# Inbox HTTP API

Use the versioned inbox routes from a signed-in browser or with an account bearer credential. The server derives the tenant and account from the credential on each request. Responses containing mailbox data use `Cache-Control: no-store`.

| Request | Response |
| --- | --- |
| `GET /api/v1/mail/messages` | JSON with `tenantId`, `accountId`, `messages`, and `hasMore`. Each message includes its opaque string `id`, its existing mailbox `localId`, its `origin` and `folder`, a move `revision`, and its Boolean `read` status. Lists up to 25 Inbox messages. |
| `GET /api/v1/mail/messages?position=25` | The same response at a zero-based offset. Positions must be decimal integers from 0 to 10000. Fetch the next page only if `hasMore` is true and adding 25 to the current position stays within 10000. Refresh from position 0 after a change, since new arrivals can shift later pages. |
| `GET /api/v1/mail/messages/{id}/body` | The existing [message body and attachment metadata](mime.md). Copy `id` from the list to build this URL, and use each attachment's supplied download URL verbatim. |
| `GET /api/v1/mail/messages/{id}/raw` | Account-scoped JSON with `source`, a preview of the first 256 KiB as UTF-8 text with replacement characters for invalid byte sequences, and a Boolean `truncated` indicator. Accepts received and Sent copy IDs. |
| `GET /api/v1/mail/messages/{id}/raw-download` | Downloads the complete stored message bytes as an attachment. Accepts received and Sent copy IDs. |

Missing credentials return 401. An invalid position returns 400. A body outside the caller's mailbox returns 404, as does a missing body. Unsupported message content returns 422.

For a command-line read, place the authorization header in a private local file named `auth.header`, with one line in the form `Authorization: Bearer <token>`. Use your instance's HTTPS origin.

```bash
curl --fail-with-body --header @auth.header https://mail.example.test/api/v1/mail/messages
```

The browser listens on `/events` and fetches the inbox again when delivery is reported or the connection is re-established. See [browser inbox](browser-inbox.md) for session and live-update behavior.
