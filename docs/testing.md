# Tests and fixtures

Unit and functional tests live in Rust with their protocol clients and domain/database/deployment fixtures. Acceptance tests for the HTTP API and the web surface run in the pinned [Node toolchain](../tests/ui/README.md), which is the requested browser-test exception grown into the API acceptance runner; Rust still owns the Compose deployment and mail fixtures. Python tests exercise Python automation only. This applies to new features as well as extensions to existing coverage. Start new features in a dedicated worktree and branch before editing, as required by [repository instructions](../AGENTS.md) and `$challenge-tdd-review`.

## Commands

```bash
# Local application HTTP tests; no Docker required.
cargo test --locked
# Run the CI mailbox and browser sequence.
bash scripts/check-mailbox-browser.sh
# Native acceptance runner; owns every Compose project and disposable volume.
cargo test --locked --test deployment -- --ignored --test-threads=2
# Check the Compose model without creating containers or volumes.
cargo test --locked --test compose_configuration -- --ignored
# Python startup and license/image-review unit tests; no Docker required.
python3 -m unittest discover -s tests -v
# Strict type checking for all first-party TypeScript sources, plus
# verification that the committed compiled output matches them.
bash scripts/check-web-typescript.sh
# Publish the browser asset folder and verify its manifest and files.
bash scripts/test-export-web.sh
# Wire-level HTTP acceptance against a locally built server binary.
cargo build --locked --bin justobox-server
node tests/ui/http.mjs
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
ruff check scripts tests
ruff format --check scripts tests
python3 scripts/review_dependencies.py
```

The deployment runner requires local Rust, Docker Compose with Linux containers, Python 3.11+ for the existing credential-preparation script, and the pinned [Node/Playwright browser tools](../tests/ui/README.md) for its UI case. If Python's executable has a different name, set `JUSTOBOX_TEST_PYTHON` to its path. All Compose arguments and provisioning SQL are passed directly to child processes without a shell; credentials/SQL stay out of command arguments and failure diagnostics. The fixture calls Python only for `scripts/start.py --prepare-only`; application setup, assertions, socket clients, lifecycle control, and teardown are Rust.

Each case reserves a unique project name and private credential directory, publishes HTTP/SMTP on ephemeral loopback ports, and creates its own database volume. Its only Compose override is `compose.test.yaml`. The runtime never receives the bootstrap credential. Tests provision through `psql` inside their own database container; no host database port is published. Rust `Drop` removes the owned project and volume on normal return or panic, including failed setup. If Docker teardown fails, it reports the project name and retains credentials for recovery. Abrupt termination of the test runner cannot run destructors; clean up that reported/identified test project explicitly. A secondary restore stack owns a separate empty volume.

The Ubuntu binary build workflow runs the 10 Rust mailbox tests in the `mailbox-tests` service before starting browser acceptance. The Rust fixture builds the Compose images once, runs migrations against disposable PostgreSQL, then replaces the database volume before starting the browser stack with the built images. The Ansible validation job runs in parallel with its own disposable fixtures. The full deployment command above also runs the ignored recovery and protocol cases. RustFS has its own integration fixture and is started separately when testing object storage.

## ESLint

Use Node.js 24.12.0, the version pinned in the ESLint workflow. From the repository root, install the locked lint dependencies, enable the repository hook, and run the same full-tree check as CI.

```bash
npm ci --prefix tools/lint --ignore-scripts --omit=optional
git config --local core.hooksPath .githooks
bash scripts/check-eslint.sh
```

The hook lints staged JavaScript and TypeScript contents. After fixing a violation, stage the corrected file and retry the commit. The [ESLint workflow](../.github/workflows/eslint.yml) runs the full-tree check on pushes and pull requests. The [configuration](../tools/lint/eslint.config.mjs) excludes vendored files and committed generated runners. Use `bash scripts/check-web-typescript.sh` to verify that the generated runners match their sources.

## Migration coverage

Before migration, application acceptance grew through the Docker foundation, mailbox storage, local SMTP and bearer-authentication increments. This task's first JMAP checks also initially used that Python harness. That split was unnecessary for a Rust application. The migration preserves all 56 Python application scenarios in 53 Rust cases, with three pairs combined. The remaining 14 Python cases concern credential automation and license/image review only.

| Former Python coverage | Rust location | Coverage retained |
| --- | --- | --- |
| Authentication: 8 cases | [auth.rs](../crates/server/tests/deployment_cases/auth.rs) | 7 cases; suspension and post-use revocation share one test. Identity, missing/expired/revoked tokens, forged scope headers, restart, privileges, and outage recovery remain. |
| JMAP: 13 cases added in this task | [jmap.rs](../crates/server/tests/deployment_cases/jmap.rs) | 11 cases; another-account denial shares the foreign-ID test, and unknown mutation shares invalid/unsupported arguments. Metadata, pagination, tenant isolation, auth failures, selection, bounds, and framing remain. |
| SMTP: 24 cases | [smtp.rs](../crates/server/tests/deployment_cases/smtp.rs), [recovery.rs](../crates/server/tests/deployment_cases/recovery.rs) | 18 protocol cases plus 6 lifecycle cases. Exact MIME/dot-stuffing, envelope sequencing/reset, recipient and size budgets, malformed paths/lines/bytes, timeouts/disconnects, account suspension, outage during DATA, pre/post-commit crashes, lost acknowledgement/retry, and restore remain. |
| Foundation: 6 cases | [recovery.rs](../crates/server/tests/deployment_cases/recovery.rs) | Repeatable migrations, absent schema marker, restricted roles/DDL, readiness outage/recovery, and container persistence. |
| Mailbox deployment: 5 cases | [recovery.rs](../crates/server/tests/deployment_cases/recovery.rs) | Container persistence, independent restore and complete byte/count comparison, absent context, row-policy isolation without filters, and denied edits/provisioning. |
| Existing Rust mailbox: 10 cases | [mailbox.rs](../crates/server/tests/mailbox.rs) | Unchanged acceptance assertions and exact raw MIME fixture; the native deployment fixture supplies its disposable Compose environment. |

Fixture implementations are in [deployment_support](../crates/server/tests/deployment_support/mod.rs), including the Rust lost-acknowledgement proxy. Raw `.eml` fixtures are binary Git artifacts to preserve CRLF bytes on every checkout. Python's [automation fixture](../tests/automation_fixtures.py) prepares credentials for Python unit tests and contains no application or Compose scenario framework.

## Evidence and review

The first eight JMAP public-boundary checks failed against the pre-feature server with HTTP 400 (request bodies unsupported), then all 13 passed before migration. Migration changes test language and fixture ownership; it does not add an application behavior for which an artificial new red test is appropriate. Coverage mapping and native execution validate the transfer.

The container build reproduced a pre-existing parallel startup race in the local HTTP fixture twice. A startup mutex now covers releasing the reserved port through waiting for the child to bind; scenario execution remains parallel. The native fixture also avoids Windows extended-length path syntax when passing credential paths to Docker Compose.

The first complete native run passed 51 of 53 cases; the two failures were migration startup failures before their scenarios began. A new public deployment regression delayed database initialization by eight seconds and reproduced the same failure: socket-based `pg_isready` reported the temporary initialization server healthy while TCP migrations could not connect. The pinned PostgreSQL entrypoint explicitly starts that temporary server with `listen_addresses=''`. The production health check now uses `pg_isready -h 127.0.0.1`, waiting for the final server. The extra regression brings the deployment suite to 54 cases.

Security/simplicity skills were unavailable, so direct reviews checked isolated project ownership, private credentials, bounded protocol clients, fixture cleanup, and retained authorization assertions. Final native execution passed all 54 cases, including the slow-initialization regression, with zero failures. Local Rust HTTP checks passed 11 cases; the retained 10 storage cases ran successfully inside the deployment recovery fixtures. The 14 Python automation cases passed with one Unix-mode check skipped on Windows. Formatting, all-target Clippy with warnings denied, Ruff complexity checks, and the 94-crate license gate passed.

Independent code and security reviewers completed separate reviews. Code review identified transient readiness connection failures and incomplete headers causing fixture panics instead of polling. Two local HTTP-boundary regressions reproduced those failures while a healthy 503/200 control passed. A fallible readiness probe with one-second socket timeouts now passes all three cases; application requests retain strict assertions. Both reviewers independently reran the three cases and closed the finding, with no remaining actionable code/security findings.

The complete 54-case deployment run preceded this fixture-only correction. After the correction, all seven authentication cases, all 11 JMAP cases, and the container-replacement case passed again (19 affected deployment checks). Local Rust verification passes all 11 HTTP cases and three readiness cases. The final changes have no unresolved actionable review findings and remain uncommitted pending explicit confirmation for the feature branch.

## MIME increment

The eight new deployment cases in [mime.rs](../crates/server/tests/deployment_cases/mime.rs) extend the native runner to 62 isolated deployment cases. They deliver MIME through SMTP before reading text and binary attachments through the public HTTP API; additionally cover foreign account/tenant identifiers, revoked/suspended credentials, database outages, malicious HTML, malformed/oversized MIME, invalid parts, and legacy charset attachment bytes. Seven local [MIME boundary cases](../crates/server/tests/mime.rs) cover part/nesting/header budgets, escaping, quoted-printable byte preservation, and rejection of hidden structure in encoded attached messages before expansion. The seventh reproduces a malformed-boundary bypass found by independent security review; the corrected preflight inspects every bounded raw colon value.

Python gains two automation regressions for nested dependency notices/attribution and required BSD terms, bringing that suite to 16 cases. Those regressions failed before extending the notice gate and passed afterward. The locked dependency inventory now contains 103 crates; see [license review](licenses.md).

The MIME HTTP contract, extraction limits, initial red test, and final verification status are recorded in [MIME evidence](mime.md). These content routes supplement the JMAP metadata subset; they do not add general JMAP client compatibility.

Final MIME verification passed all 26 affected deployment cases (authentication, JMAP and MIME), all 21 active local Rust checks, and the storage replacement case including its 10 database tests. Python's 16-case automation suite passed with one platform skip; formatting, all-target Clippy, Ruff, and the 103-crate license gate passed. Independent code/security reviews closed after the malformed-boundary regression and fix. See [MIME evidence](mime.md#verification) for commands, limits, and the distinction between interrupted infrastructure runs and the final passing run. The full 62-case deployment suite was not rerun for this increment.

## Browser increment

The native runner now contains 85 isolated deployment cases, adding password sessions, device/history/revocation scope, account-generation transitions, socket admission/expiry/deadlines, and combined SMTP/crash/body/download/empty restore coverage. The explicit Playwright UI exception keeps its browser checks in [the UI runner](../tests/ui/README.md), with Rust owning mail and deployment fixtures. Its extended case verifies keyboard focus, persistent sign-in, exact binary downloads, inert email, live resynchronization, session controls, delayed identity checks, serialized sign-out, and blocked old-account queries.

The last full 85-case run passed all 84 backend cases and exposed a UI-only account-transition failure. A deterministic browser regression held the previous account's inbox response while requiring the newly signed-in inbox to load. After request cancellation and generation-owned refresh state corrected it, the entire extended Playwright case passed. This is full-backend plus affected-browser verification, not a claim that the 85-case command was repeated after the final JavaScript correction. Runtime Rust/SQL did not change after that full run.

All 29 active local Rust checks pass: 17 HTTP, four readiness-fixture, one injected-disconnect fixture, and seven MIME cases. The retained ten database storage checks pass within deployment recovery. Python's 17 automation cases pass with one platform skip; formatting, all-target Clippy with warnings denied, Ruff, and the 123-crate license gate pass.

The readiness probe now allows its service's database timeout budgets to finish; a 1.2-second delayed 503 regression failed with status 0 before the correction. The deliberate lost-reply SMTP fixture accepts a reset only at that injected disconnect boundary; ordinary replies and the independent upstream 250 assertion remain strict. Both fixture regressions and affected deployment cases pass.

Separate code/security reviews and focused follow-up reviews closed all findings, including transport-independent socket reads, account-history ownership, delayed reconnect identity, sign-out serialization, and obsolete refresh finalization. See [the contract and detailed evidence](browser-inbox.md#verification-and-review-closure) for limits, red/green history and review scope.
