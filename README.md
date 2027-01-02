# Justobox

Justobox uses the `justobox.com` product domain and the [justobox/justobox](https://github.com/justobox/justobox) repository.

The rename requires a fresh PostgreSQL volume and deployment configuration using the current names below. Export any data you need from an earlier installation before provisioning a fresh stack.

Self-hosted Rust mail, calendar, and drive suite. The current implementation provides the Docker/PostgreSQL foundation, mailbox storage, a bounded local SMTP receiver, bearer account authentication, and read-only JMAP metadata API described in [the plan](docs/plan.md), plus bounded MIME bodies and attachment downloads. The local [password browser inbox](docs/browser-inbox.md) adds persistent sessions, live mail hints, and device/authentication history. Calendar and drive remain subsequent work. [TLS submission](docs/submission.md) queues authenticated outbound mail; an opt-in [SMTP relay worker](docs/outbound.md) dispatches it with per-recipient retries and [optional DKIM signing](docs/dkim.md) with DNS record output, a bounded publication check and operator rotation guidance. Internet deployment acceptance remains incomplete.

[Ansible provisioning](ansible/README.md) prepares dedicated Debian/Ubuntu VMs with supplied binaries, PostgreSQL, Certbot, systemd and host firewall rules.

All product code is intended to be open source except the separate email antifraud service, which may use standard free or SaaS integrations. See [scope and tentative pricing](docs/plan.md#open-source-scope-and-tentative-pricing) for the initial EUR 12/year antifraud and EUR 25 full SaaS price guesses and the remaining pricing decisions. Justobox's own license has not yet been selected.

Requires Docker Engine with Compose v2, Linux containers, and Python 3.11+ on the host. From a clean checkout:

```bash
python3 scripts/start.py
```

This generates three independent deployment credentials in `.secrets/`, builds and tests the Rust service in Docker, initializes PostgreSQL, runs migrations, and waits for the application to become healthy. Existing credentials are reused. On Windows, invoke the available Python executable if it is named differently. No local Rust installation or Python packages are required to start the stack.

Readiness is at <http://127.0.0.1:8080/ready>; it returns `schema_version=16` with HTTP 200 after reading PostgreSQL as `justobox_runtime`, or HTTP 503 on failure. `/live` reports process liveness independently of PostgreSQL. Both are small operational endpoints, bound to host loopback.

`GET /account` verifies an operator-issued bearer credential and returns its tenant and account identity. See [authentication](docs/authentication.md) to provision, use, expire, and revoke credentials. `POST /jmap` lists the authenticated Inbox, queries message IDs, and reads message metadata. See the [supported subset](docs/jmap.md) for request examples and limits; general JMAP client compatibility remains work. Authenticated message bodies and attachment downloads use the separate local [content endpoints](docs/mime.md), with conservative HTML handling and parsing limits.

On a fresh database, run `docker compose logs migrate` to find the one-time administrator setup link. Open it and enter your email and password. The next step asks which mail domain to use and shows how to publish address, MX, SPF, DKIM, DMARC and reverse DNS records at your DNS and hosting providers. You can sign in at <http://127.0.0.1:8080/> at any time or revisit the DNS guide at <http://127.0.0.1:8080/setup#dns>. For outgoing mail, see [SMTP relay delivery](docs/outbound.md) and [DKIM signing](docs/dkim.md). The setup link expires after 30 minutes. If setup is incomplete, run `docker compose run --rm --no-deps migrate setup-link` to generate a new link. After the administrator exists, the same command reports that setup is closed and shows the administrator email. Forgot the administrator password? Run `docker compose run --rm --no-deps migrate setup-link --reset` to issue a link that sets a new password for that administrator; data is preserved and the link is usable once. Keep the links and migration logs private. See [account provisioning and recovery](docs/browser-inbox.md#local-provisioning-and-recovery) for existing installations. Sessions last up to 180 days, with a 30-day inactivity limit and revocation controls. Set `JUSTOBOX_BROWSER_ORIGIN` to the exact browser origin when changing host or port. SSO and two-factor authentication are planned extensions; neither is available yet.

The local SMTP receiver listens at `127.0.0.1:2525`. Only active, provisioned recipient addresses are accepted. See [local SMTP](docs/smtp.md) for setup, supported commands, resource limits, and crash/acknowledgement behavior. It is a development receiver without authentication or TLS; keep the host binding private.

See the [configuration reference](docs/configuration.md) for binary settings, Compose profiles, and secret files. Set `JUSTOBOX_HTTP_PORT` or `JUSTOBOX_SMTP_PORT` to change the corresponding port. Use `--secret-directory /private/path` or `JUSTOBOX_SECRET_DIR` to supply an existing credential directory. The files `bootstrap`, `migrator`, and `runtime` must each contain 32–1024 bytes without newlines or NULs. Keep these files private and backed up alongside the database. The startup helper restricts directory access to the current user (Unix mode 0700, or a Windows ACL). On Unix, keep the three regular, unlinked password files in that private directory. The startup helper sets their mode to 0644 so the unprivileged service users can read the individual read-only Compose mounts. The directory permissions restrict access to those files on the host.

If a previous first boot logged a permission error in `001_roles.sh`, check `docker compose logs db`. PostgreSQL runs initialization scripts only on an empty data directory. Use a fresh volume for a disposable stack. For a deployment with data, preserve the volume and recover the database roles with the original credentials before retrying startup.

```bash
docker compose down                  # retain database volume
python3 scripts/start.py             # reuse credentials and persisted data
docker compose logs app smtp migrate db
```

Compose creates a project-scoped persistent volume and a private database network; PostgreSQL has no published port. The bootstrap superuser creates roles and the schema only when the volume is empty. The one-shot migration container has the migration credential. The application receives only its runtime credential and can read the schema marker but cannot change it. The runtime can also look up active recipients and insert/read mailbox messages. It can create the first account through the one-time setup function. It cannot provision subsequent accounts, edit messages, read/manage credential hashes, or change the schema. A restricted database function verifies account credentials. Changing secret files does not rotate existing PostgreSQL passwords: perform an explicit database password rotation and replace the corresponding secret. Never regenerate lost secrets for an existing volume. Failed initialization requires operator repair or reinitialization of a confirmed disposable volume; the startup command never deletes database data to recover.

Database connections use SCRAM authentication over the private Docker network, without transport encryption. Do not expose PostgreSQL or these HTTP endpoints to an untrusted network. The foundation is for local development; internet deployment, TLS, production backups, and upgrades follow the plan.

## Local S3 storage

Set `JUSTOBOX_RUSTFS_IMAGE` to an image digest reviewed under the [license policy](docs/licenses.md). In your shell or private Compose environment file, set `JUSTOBOX_RUSTFS_ACCESS_KEY` and `JUSTOBOX_RUSTFS_SECRET_KEY` for RustFS administration and a separate pair, `JUSTOBOX_S3_ACCESS_KEY` and `JUSTOBOX_S3_SECRET_KEY`, for the application.

```sh
docker compose -f compose.yaml -f compose.storage.yaml up -d --build
```

From the host, use an S3 administration client with the RustFS administrator credentials and the endpoint `http://127.0.0.1:9000` to create a private `justobox` bucket and grant the application credentials access to that bucket. Set `JUSTOBOX_S3_BUCKET` to use a different bucket and `JUSTOBOX_S3_PORT` to change the published host port. Compose stores RustFS data in the `object-data` volume. Verify the application can authenticate and list the bucket:

```sh
docker compose -f compose.yaml -f compose.storage.yaml run --rm --no-deps app storage-check
```

With Docker Compose available, run the live RustFS acceptance test:

```sh
cargo test --locked --test rustfs -- --ignored
```

The test pins the official RustFS 1.0.7 image [for validation](docs/licenses.md#rustfs-acceptance-image). It uses an isolated Compose project, a disposable volume, a random loopback port, and generated credentials. It checks scoped bucket access, object creation and exact reads, duplicate-create rejection, replacement, and deletion.

When S3 is configured, the composer accepts dropped or selected files. The HTTP service also moves exact MIME for newly received messages with supported attachments into the bucket after PostgreSQL accepts delivery. Keep the bucket private and back it up with PostgreSQL before relying on archived mail. See [attachment behavior and recovery](docs/attachments.md).

## Build a Linux distribution

From the repository root on Ubuntu 24.04 x86-64, with the Rust toolchain, Node.js 18+, npm, and Python 3 installed, run:

```bash
npm ci --prefix tests/ui --ignore-scripts --omit=optional
bash scripts/release-linux.sh
```

The script runs the locked Cargo release build and exports the browser resources with the pinned TypeScript compiler. It writes a tarball and SHA-256 checksum under `target/linux-release/`. Verify the checksum before extracting the archive. Ship the release binary, complete `web/` directory (including `manifest.json`), and `third-party/` notices together. Set `JUSTOBOX_WEB_DIR` to the extracted `web/` directory when running the binary. Node.js and npm are build tools.

For a container distribution, run `docker compose build`. The Node build stage exports the web resources into the Justobox runtime image. Rust serves assets, API, sessions, and WebSockets on the published loopback browser port. PostgreSQL uses its own pinned image and persistent volume. Use the documented Ansible deployment for public HTTPS. When upgrading an existing Compose project, run `docker compose up -d --build --remove-orphans` to free the old proxy's host port while keeping the database volume. Before external distribution, select a Justobox product license and satisfy the [deployment license obligations](docs/licenses.md#deployment-and-toolchain-components).

## Deployment tests

Run the application acceptance suite with local Rust, Docker Compose, Python 3.11+ (used only by credential preparation), and Node.js 18+ for the requested [Playwright UI checks](tests/ui/README.md):

```bash
npm --prefix tests/ui ci --ignore-scripts --omit=optional
npm --prefix tests/ui exec -- playwright install chromium
cargo test --locked --test deployment -- --ignored --test-threads=2
```

The Rust harness owns each isolated Compose project, credentials, protocol and database fixtures, and disposable-volume cleanup, including on test failure. It covers HTTP authentication/JMAP, SMTP, migrations, privileges, crash durability, and backup restoration. It also runs the Rust storage cases in Docker through `compose.test.yaml`. No production data or existing deployment is used. If Python is not named `python3`, `python`, or `py`, set `JUSTOBOX_TEST_PYTHON` to its executable path. See [testing and migration coverage](docs/testing.md).

Ordinary `cargo test --locked` runs local HTTP-boundary tests; deployment and storage cases are explicitly ignored until their isolated fixtures are supplied. Docker builds run these local tests and all-target Clippy with warnings denied. Python tests cover only the Python startup and license/image-review automation:

```bash
python3 -m unittest discover -s tests -v
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
ruff check scripts tests
ruff format --check scripts tests
```

Clippy limits functions to 40 counted lines and cognitive complexity 10. Python limits cyclomatic complexity to 6, branches to 6, arguments to 5, and statements to 25 per function. Tests use acceptance-language cases and reusable fixtures.

See [license review](docs/licenses.md) and [implementation evidence](docs/foundation.md) for dependency selections, the approved tools/OS exception, and review results. See [mailbox storage evidence](docs/mailbox.md), [SMTP evidence](docs/smtp.md), and [authentication evidence](docs/authentication.md) for the current boundaries. See [JMAP metadata reads](docs/jmap.md) for the current API boundary. See [MIME bodies and attachment access](docs/mime.md) for content limits and HTML policy. See [browser inbox verification](docs/browser-inbox.md) for this increment's acceptance and review status.

