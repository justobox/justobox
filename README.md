# Julim

Self-hosted Rust mail, calendar, and drive suite. The first implementation round
provides the Docker/PostgreSQL foundation described in [the plan](docs/plan.md).
Mail, calendar, drive, and account APIs are subsequent stages.

All product code is intended to be open source except the separate email
antifraud service, which may use standard free or SaaS integrations. See
[scope and tentative pricing](docs/plan.md#open-source-scope-and-tentative-pricing)
for the initial EUR 12/year antifraud and EUR 25 full SaaS price guesses and
the remaining pricing decisions. Julim's own license has not yet been selected.

Requires Docker Engine with Compose v2, Linux containers, and Python 3.11+ on the
host. From a clean checkout:

```bash
python3 scripts/start.py
```

This generates three independent deployment credentials in `.secrets/`, builds
and tests the Rust service in Docker, initializes PostgreSQL, runs migrations,
and waits for the application to become healthy. Existing credentials are reused.
On Windows, invoke the available Python executable if it is named differently.
No local Rust installation or Python packages are required to start the stack.

Readiness is at <http://127.0.0.1:8080/ready>; it returns `schema_version=1` with
HTTP 200 after reading PostgreSQL as `julim_runtime`, or HTTP 503 on failure.
`/live` reports process liveness independently of PostgreSQL. Both are small
operational endpoints, bound to host loopback. This is not yet a general web API.

Set `JULIM_HTTP_PORT` to change the port. Use `--secret-directory /private/path`
or `JULIM_SECRET_DIR` to supply an existing credential directory. The files
`bootstrap`, `migrator`, and `runtime` must each contain 32–1024 bytes without
newlines or NULs. Keep these files private and backed up alongside the database.
The startup helper restricts directory access to the current user (Unix mode
0700, or a Windows ACL); newly created Unix files use mode 0600.

```bash
docker compose down                  # retain database volume
python3 scripts/start.py             # reuse credentials and persisted data
docker compose logs app migrate db
```

Compose creates a project-scoped persistent volume and a private database
network; PostgreSQL has no published port. The bootstrap superuser creates
roles and the schema only when the volume is empty. The one-shot migration
container has the migration credential. The application receives only its
runtime credential and can read the schema marker but cannot change it.
Changing secret files does not rotate existing PostgreSQL passwords: perform
an explicit database password rotation and replace the corresponding secret.
Never regenerate lost secrets for an existing volume. Failed initialization
requires operator repair or reinitialization of a confirmed disposable volume;
the startup command never deletes database data to recover.

Database connections use SCRAM authentication over the private Docker network,
without transport encryption. Do not expose PostgreSQL or these HTTP endpoints
to an untrusted network. The foundation is for local development; internet
deployment, TLS, backups, upgrades, and content authorization follow the plan.

Run the acceptance suite (each run owns an isolated Compose project and removes
its disposable database volume, even on failure):

```bash
python3 -m unittest discover -s tests -v
```

The suite tests container replacement, database outage/recovery, repeatable
migrations, role privileges, credential handling, and license-review gates.
Docker builds run Rust HTTP-boundary tests and Clippy with warnings denied.
With local Rust and Ruff installed, additional developer checks are:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
ruff check scripts tests
ruff format --check scripts tests
```

Clippy limits functions to 40 counted lines and cognitive complexity 10. Python
limits cyclomatic complexity to 6, branches to 6, arguments to 5, and statements
to 25 per function. Tests use acceptance-language cases and reusable fixtures.

See [license review](docs/licenses.md) and [implementation evidence](docs/foundation.md)
for dependency selections, the approved tools/OS exception, and review results.

