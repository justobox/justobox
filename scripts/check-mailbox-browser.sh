#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

npm ci --prefix tests/ui --ignore-scripts --omit=optional
npm exec --offline --prefix tests/ui -- playwright install --with-deps chromium
cargo test --locked --test deployment browser::mailbox_then_browser -- --ignored --nocapture
