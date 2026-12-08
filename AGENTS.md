# Repository instructions

Implement application logic, workflows, and transaction orchestration in Rust. Use PostgreSQL for schema, constraints, and parameterized data operations. Use stored functions or PL/pgSQL only for a critical database boundary that Rust and ordinary SQL cannot enforce without weakening guarantees or granting broader privileges. Document the specific reason beside each exception.

Define structured request, response, and persisted payload schemas with typed Rust structs or enums and Serde. Deserialize directly into those types and serialize from them. Do not hand-parse structured payloads using generic JSON values, string operations, or ad hoc field extraction.

Keep business rules and workflow decisions separate from persistence. Put SQL, database transactions, and row mapping in repository modules. Call typed repository operations from the business layer and keep transport handling at the boundary.

Prioritize a clear, low-friction user experience in every change. Check what a new user sees on first run, whether the next action is obvious, and whether errors give the user a concrete way to recover.

Keep visible content and controls in place during loading, refreshes, and live updates. Omit temporary progress rows that shift the layout. Put necessary feedback in an existing control or a reserved status area and keep actionable errors accessible.

Give each navigable page or section a stable URL that restores the same view on refresh and direct navigation. Use `/mail` as the browser mail base path. Check reload and back/forward behavior when changing navigation.

Use the locally vendored Alpine CSP bundle for browser event bindings and state-driven rendering. Keep component state and request handling in typed TypeScript. Bind events and render state with Alpine directives, and render untrusted text with `x-text`.

For every request, read and apply the repository's [$challenge-tdd-review skill](.agents/skills/challenge-tdd-review/SKILL.md). For implementation requests, use exactly one reviewer agent for code and security review, reuse that same agent for every re-review, return feedback to the primary implementer, and resolve findings before finishing. Do not spawn additional review agents for specialties or iterations. For questions and planning, apply its proportional assessment steps.

After final verification and reviews, follow the challenge-tdd-review skill's pull request workflow. Keep unrelated changes out of the commit.

Go challenging and re-asking on sub-optimal, contradictory behaviour.

Start every new feature in a dedicated Git worktree and feature branch before editing. Inspect existing worktrees and choose the correct base; preserve unrelated work. Keep implementation, tests, reviews, and the final diff in that worktree. Merge only with explicit authorization.

Keep unit tests and functional tests in the implementation language (Rust for Justobox), including protocol clients, domain fixtures, and database fixtures. Acceptance tests for the HTTP API and the web surface run in the pinned Node.js toolchain under `tests/ui`: browser UI through Playwright and wire-level HTTP through `tests/ui/http.mts`. Their compiled output stays committed so host and CI runners can start them directly with Node. Keep Python tests for Python automation. A deployment script may start tools, but must not become a parallel application test framework. Preserve coverage when migrating existing tests.

Keep instructions and documentation portable. Use relative links for repository files and skill names for installed skills; do not hard-code usernames, drive letters, or machine-specific absolute paths. Prefer Unix-style paths with forward slashes. Resolve local paths from the current environment when needed.

Write prose txt and Markdown documents with one line per paragraph. Do not insert manual line breaks inside a paragraph; separate paragraphs with a blank line. Reflow prose only; keep fenced code blocks, tables, headings, and list markers verbatim when rewrapping. Never reflow machine-readable manifests, test fixtures, or vendored third-party files.

Follow Unix-style conventions for repository automation. Use Bash scripts, or Python 3 when it improves readability and testability. Use `uv` to manage the Python interpreter and run Python scripts and tests locally. For standalone scripts, use `uv run --no-project python path/to/script.py`. Prefer Python's standard library and add tests for Python automation. Do not introduce PowerShell scripts; migrate existing ones when changing them. Use LF line endings for shell scripts and mark directly invoked shell scripts executable.

Put CI logic in testable Bash or Python tools that run locally and are called from CI. Keep workflow YAML focused on triggers, permissions, and orchestration.

Keep code and tests within the checked-in complexity limits. Run Clippy with warnings denied for all Rust targets, including tests. Use helpers and reusable fixtures instead of long scenario functions. Write unit tests in acceptance language: name the user-visible condition and expected behavior; express arrange/act/assert intent through domain helpers, keeping setup, transport, and cleanup details in fixtures. Run the configured Python complexity checks for Python automation and tests. Do not suppress limits to accommodate long functions; split responsibilities or simplify them.

For each follow TDD: generate whole minimal covering all test gaps test cases. First write the smallest test at the relevant public boundary. Run it and record the expected failure. Implement enough to pass, rerun it, then simplify with the tests green. Use isolated Compose projects and disposable test volumes for database and end-to-end tests.

After each passing round, run the available security and simplicity review skills. If either skill is unavailable, record that and perform the corresponding review directly. The security pass checks changed trust boundaries, tenant authorization, credentials, resource limits, and failure recovery. The simplicity pass looks for unused abstractions, duplicated state, and services the demonstrated behavior can do without. Turn findings into failing regression tests where applicable and rerun the affected suite after fixes.

## PostgreSQL table layout

When designing a new table, account for PostgreSQL's row alignment and padding. Consider grouping fixed-width columns by decreasing alignment requirement and placing variable-width columns afterward. Compare candidate orders with `pg_column_size` on representative rows when the savings matter, including common NULL patterns and variable-width values. Preserve the types, constraints, and nullability required by the data model. Use measured savings and migration cost to decide whether to rewrite an existing table. [PostgreSQL table row layout](https://www.postgresql.org/docs/18/storage-page-layout.html)

## Licensing

Approved scope exception (2026-11-22): independently distributed build tools and OS packages may use GPL-family terms. Justobox's own code and Rust crate dependencies must remain free of GPL-family terms. Record those OS/tool components and their obligations as described in docs/licenses.md; this exception does not waive redistribution requirements.

- Do not adopt GPL, LGPL, or AGPL terms, including all versions, later-version grants, and variants with exceptions.
- Review direct and transitive dependencies, build and test dependencies, forks, copied code, web assets, and components distributed in installers or container images before adding or updating them.
- Verify the exact revision's license files and notices against its declared SPDX expression. For OR alternatives, record the independent non-GPL-family option selected. For AND combinations, review every required license. Resolve missing or ambiguous terms before inclusion.
- Record the component, version or revision, source, selected terms, and attribution or redistribution obligations. Preserve required notices in releases. For forks, retain upstream provenance and review license changes when syncing.
