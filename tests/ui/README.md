# Browser acceptance with Playwright

The user requested Playwright for headless UI acceptance. Rust owns the isolated
Compose project, accounts, password fixture, and SMTP delivery; the UI runner
checks actual browser interaction using those disposable resources. The Node
runner is a scoped exception to Rust-only application tests for this requested
UI tool. It never provisions a live deployment or receives real user credentials.

First-party browser and runner sources are TypeScript, strictly type-checked and
compiled with the pinned toolchain here:

- `inbox.mts` is this runner's source; its compiled `inbox.mjs` is committed so
  the Rust fixture can start it directly with Node.
- The browser inbox and setup scripts live in
  [`crates/server/web`](../../crates/server/web) as `inbox.ts` and `setup.ts`;
  their compiled `inbox.js` and `setup.js` are committed at the same paths the
  Rust server embeds, keeping the Rust build free of Node. Regenerate them
  after every source change with the build command below.
- Browser sources are compiled without Node typings, so accidental use of
  host APIs in browser code fails type checking.

Install Node.js 18+ and the pinned host-only test dependencies:

```bash
cd tests/ui
npm ci --ignore-scripts --omit=optional
npx playwright install chromium
npm run typecheck   # strict tsc for runner and browser sources
npm run build       # regenerate the committed compiled output
cd ../..
cargo test --locked --test deployment browser::when_using_the_browser -- --ignored --test-threads=1
```

Docker Compose with Linux containers, local Rust, and Python for the existing
credential-preparation helper are also required. See [test commands](../../docs/testing.md).
The complete deployment command includes this test. The Rust fixture fixes the
random published HTTP port before configuring the exact browser Origin.

Coverage includes rejected passwords, persistent sign-in/reload, inert email
text, exact binary downloads, reconnect/resync, session history and revocation,
late responses after logout, account changes in a second tab (including a slow
identity response), and repeated sign-out while its first response is delayed.
An old-account query is also held while the new account must populate its inbox,
then released to verify cancellation and generation isolation. Malformed server
payloads for the inbox query, message body, session list, and identity are
rejected with an inline recoverable error instead of rendering unvalidated data
or creating a half-signed-in state.
No email is interpreted as Alpine markup and no remote mail content is fetched.

`scripts/check-web-typescript.sh` runs the strict type checks and verifies that
the committed compiled output still matches the TypeScript sources; run it from
the repository root after installing the toolchain above. It is part of
`scripts/check-linux.sh`.

`package-lock.json` pins Playwright/playwright-core 1.58.2, TypeScript 5.9.3
and @types/node 24.19.4 to npm integrity hashes. The current TypeScript 7
release distributes its compiler as platform binaries through optional packages,
which the pinned `--omit=optional` install excludes, so the maintained 5.9
JavaScript line is selected instead. Optional native dependencies are excluded.
The browser binaries are independently downloaded test tools. Keep their notices
and inspect the complete dependency and browser/tool inventory again on
upgrades; see [licensing](../../docs/licenses.md).
Neither Node packages nor browser binaries are included in the Justobox image.
