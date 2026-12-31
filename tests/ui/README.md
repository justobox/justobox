# Browser and HTTP acceptance with Node.js

The pinned Node toolchain here owns two acceptance surfaces, per the repository's testing policy in [AGENTS.md](../../AGENTS.md): headless browser interaction through Playwright, and wire-level HTTP acceptance through `http.mts`, migrated from the former Rust local HTTP suite. Rust owns the isolated Compose project, accounts, password fixture, and SMTP delivery, and keeps unit and functional tests; these runners check the requested acceptance behavior using disposable resources. They never provision a live deployment or receive real user credentials.

First-party browser and runner sources are TypeScript, strictly type-checked and compiled with the pinned toolchain here:

- `inbox.mts` is the Playwright runner's source; its compiled `inbox.mjs` is committed so the Rust fixture can start it directly with Node.
- `http.mts` is the HTTP acceptance runner's source; its compiled `http.mjs` is committed the same way. Each case spawns the locally built `justobox-server` with an unreachable database and a published web folder, then speaks raw TCP: request framing, header budgets, credential handling, origin denial, and the served pages and assets. Rejections that close the connection with unread request bytes are tolerated as resets, matching the TCP behavior of the server's bounded reader.
- The browser inbox and setup scripts live in [`crates/server/web`](../../crates/server/web) as `inbox.ts` and `setup.ts`. They are compiled into the published web folder by [`scripts/export-web.mts`](../../scripts/export-web.mts) at build time; the Justobox runtime image and the native release archive ship that folder. Rust serves the same asset manifest in Compose and native deployments.
- Browser sources are compiled without Node typings, so accidental use of host APIs in browser code fails type checking.

Install Node.js 18+ and the pinned host-only test dependencies:

```bash
cd tests/ui
npm ci --ignore-scripts --omit=optional
npx playwright install chromium
npm run typecheck   # strict tsc for runner and browser sources
npm run build       # regenerate the committed compiled output
cd ../..
# Wire-level HTTP acceptance against the local debug binary.
cargo build --locked --bin justobox-server
node tests/ui/http.mjs
# Browser acceptance through the Rust Compose fixture.
cargo test --locked --test deployment browser::when_using_the_browser -- --ignored --test-threads=1
```

Docker Compose with Linux containers, local Rust, and Python for the existing credential-preparation helper are also required. See [test commands](../../docs/testing.md). The complete deployment command includes this test. The Rust fixture fixes the random published HTTP port before configuring the exact browser Origin.

Coverage includes rejected passwords, persistent sign-in/reload, inert email text, exact binary downloads, reconnect/resync, session history and revocation, late responses after logout, account changes in a second tab (including a slow identity response), and repeated sign-out while its first response is delayed. An old-account query is also held while the new account must populate its inbox, then released to verify cancellation and generation isolation. Malformed server payloads for the inbox query, message body, session list, and identity are rejected with an inline recoverable error instead of rendering unvalidated data or creating a half-signed-in state. No email is interpreted as Alpine markup and no remote mail content is fetched.

`scripts/check-web-typescript.sh` runs the strict type checks and verifies that the committed compiled output still matches the TypeScript sources; run it from the repository root after installing the toolchain above. It is part of `scripts/check-linux.sh`.

## JavaScript and TypeScript lint

Run the following from the repository root with Node.js 24.12.0, the version pinned in CI:

```bash
npm ci --prefix tools/lint --ignore-scripts --omit=optional
bash scripts/check-eslint.sh
git config --local core.hooksPath .githooks
```

The last command installs the repository-managed Git hook. If you already use custom hooks, invoke `bash scripts/check-eslint.sh --staged` from your existing pre-commit hook. Git shares the local hook path across linked worktrees, so install the lint packages in each worktree where you use this hook. The hook checks staged file contents. CI runs the same ESLint configuration over the repository on every push and pull request. Vendored code and the three committed compiler outputs are excluded. The TypeScript drift check above verifies those outputs.

`package-lock.json` pins Playwright/playwright-core 1.58.2, TypeScript 5.9.3 and @types/node 24.19.4 to npm integrity hashes. The current TypeScript 7 release distributes its compiler as platform binaries through optional packages, which the pinned `--omit=optional` install excludes, so the maintained 5.9 JavaScript line is selected instead. Optional native dependencies are excluded. The browser binaries are independently downloaded test tools. Keep their notices and inspect the complete dependency and browser/tool inventory again on upgrades; see [licensing](../../docs/licenses.md). Neither Node packages nor browser binaries are included in the Justobox image.
