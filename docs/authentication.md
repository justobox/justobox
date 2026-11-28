# Local account authentication

The increment evidence below records its original verification. Application
acceptance tests and their fixtures now live in Rust; see the current
[test commands and migration coverage](testing.md). Python tests cover only
Python automation.

Stage 2 now has operator-issued bearer credentials and `GET /account`. This is
the bearer authentication boundary used by [JMAP metadata reads](jmap.md) and
[MIME content reads](mime.md). The [browser inbox](browser-inbox.md) separately
uses operator-provisioned passwords and persistent, revocable session cookies,
with a shared account scope and future SSO/2FA boundary.
Keep the existing loopback HTTP binding. Bearer credentials require TLS before
use over an untrusted network; the current development server has no TLS.

## Provision and use a credential

Start the stack and provision an account as described in [local SMTP](smtp.md).
Generate a 256-bit random credential in the private `.secrets` directory created
by startup. This Bash example writes the credential once with restrictive Unix
permissions; Windows relies on the directory ACL set by startup. It prints only
the SHA-256 hash for provisioning, never the bearer credential:

```bash
python3 - <<'PY'
import hashlib
import os
import secrets

token = secrets.token_hex(32)
descriptor = os.open('.secrets/account-token', os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
with os.fdopen(descriptor, 'w', encoding='ascii') as output:
    output.write(token)
print(hashlib.sha256(token.encode('ascii')).hexdigest())
PY
docker compose exec db psql -U justobox_bootstrap -d justobox -v ON_ERROR_STOP=1
```

In that administrator session, insert the printed hash for the intended existing
account. Replace `HASH_FROM_ABOVE` and select the tenant, account, and expiry:

```sql
INSERT INTO justobox.access_tokens (token_hash, tenant_id, account_id, expires_at)
VALUES (decode('HASH_FROM_ABOVE', 'hex'), 1, 1, now() + interval '1 day');
```

Use the credential from its file, without putting it in URLs, shell history, or
process arguments. In Python (adjust the HTTP port if configured differently):

```python
from pathlib import Path
from urllib.request import Request, urlopen

token = Path('.secrets/account-token').read_text(encoding='ascii')
request = Request('http://127.0.0.1:8080/account', headers={'Authorization': f'Bearer {token}'})
with urlopen(request, timeout=10) as response:
    print(response.read().decode())
```

Success returns HTTP 200 and JSON such as `{"tenantId":"1","accountId":"1"}`.
Identifiers are decimal strings, avoiding precision loss in browser clients.
The server derives both from the credential; caller-supplied account headers
cannot change that identity. Header names and the Bearer scheme are case
insensitive; tokens are exactly 64 lowercase hexadecimal characters.

Revoke by hash in the administrator session:

```sql
UPDATE justobox.access_tokens SET revoked = true
WHERE token_hash = decode('HASH_FROM_ABOVE', 'hex');
```

Expiry, revocation, or setting the account's `active` flag to false denies the
next verification. A request already verified before a concurrent revocation
can finish. Rotate by issuing a fresh credential and revoking the old one.
Delete the local credential file after revocation; never reuse it. Do not include
these files or the `access_tokens` table in tenant/person backups. Whole-instance
recovery must preserve later revocations or invalidate recovered tokens before
serving traffic. The existing scoped mailbox backup fixture excludes this table.

## Security and resource boundary

PostgreSQL stores only hashes of high-entropy random credentials. These are not
password hashes and must never be used for human-chosen passwords. The runtime
cannot read, insert, update, or delete bearer credential rows. A migration-owned
`SECURITY DEFINER` function, with a fixed `pg_catalog` search path and no public
execution privilege, returns only an active account's identity for a matching,
unexpired, non-revoked token. Provisioning is an explicit administrator operation.
The SMTP process still shares the runtime role; it does not use authentication.

The application never logs credentials or database error details. Tokens pass to
PostgreSQL as bound parameters: keep SQL parameter logging and proxy Authorization
logging disabled/redacted. The private database network still uses unencrypted
SCRAM connections. Database administrators and the local operator are trusted.

Missing, malformed, unknown, expired, revoked, and suspended credentials receive
HTTP 401, a `WWW-Authenticate: Bearer` challenge, and the same generic body.
Malformed HTTP headers or duplicate Authorization headers receive 400. Database
failure receives a generic 503 and grants no identity; recovery needs no restart.
All responses have `Cache-Control: no-store`. The existing four workers and
16-socket queue remain bounded; requests have a two-second header deadline,
1 KiB request-line and 8 KiB total header limits, and two-second database
connection/statement limits. The current server permits bounded JSON only on
the JMAP and browser session routes; other bodies and transfer encoding are
rejected. Ordinary HTTP connections close after one response, with no CORS grants;
the browser increment adds separately bounded socket upgrades.

## TDD and review evidence

The first HTTP acceptance test failed with 404 where 401 was required. The Docker
build also rejected the three initial authentication/header test cases before
implementation. They then passed with the authentication boundary in place.
Database-backed acceptance checks cover same-tenant and cross-tenant identities,
caller-supplied scope, missing/unknown/expired/revoked tokens, immediate suspension
and revocation after use, runtime credential privileges, public function grants,
application replacement, and database outage/recovery. Every database run uses
an isolated Compose project and removes its disposable volume on cleanup.

Security and simplicity review skills were unavailable. Direct reviews after the
passing rounds checked credential storage, the definer/search-path boundary,
account scope, revocation, bounded requests/workers, and outage recovery. No
additional runtime service, dependency, cache, or token refresh state was needed.
The existing reviewed PostgreSQL SHA-256 implementation avoids adding a crypto
dependency. Rust Clippy runs for all targets with warnings denied; Python tests
and fixtures use the configured Ruff complexity limits without exemptions.

Final verification ran 57 Python acceptance cases successfully, with one Unix-only
permission case skipped on Windows. All 11 Rust HTTP cases passed locally and in
Docker, and all ten database mailbox cases passed in the disposable Compose
fixture. The eight authentication cases passed again after moving transport and
recovery details into domain fixtures. Formatting, all-target Clippy with warnings
denied, Ruff complexity checks, and the unchanged dependency license gate passed.
Final direct security and simplicity reviews found no further changes needed for
this local authentication scope.
