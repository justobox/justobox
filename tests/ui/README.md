# Browser acceptance with Playwright

The user requested Playwright for headless UI acceptance. Rust owns the isolated
Compose project, accounts, password fixture, and SMTP delivery; `inbox.mjs`
checks actual browser interaction using those disposable resources. The Node
runner is a scoped exception to Rust-only application tests for this requested
UI tool. It never provisions a live deployment or receives real user credentials.

Install Node.js 18+ and the pinned host-only test dependencies:

```bash
cd tests/ui
npm ci --ignore-scripts --omit=optional
npx playwright install chromium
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
then released to verify cancellation and generation isolation.
No email is interpreted as Alpine markup and no remote mail content is fetched.

`package-lock.json` pins Playwright/playwright-core 1.58.2 and npm integrity hashes.
Optional native dependencies are excluded. The browser binaries are independently
downloaded test tools. Keep their notices and inspect the complete dependency and
browser/tool inventory again on upgrades; see [licensing](../../docs/licenses.md).
Neither Node packages nor browser binaries are included in the Justobox image.
