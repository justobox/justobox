#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

npm ci --prefix tests/ui --ignore-scripts --omit=optional
npm exec --offline --prefix tests/ui -- playwright install --with-deps chromium
cargo test --locked --test deployment browser::mailbox_then_browser -- --ignored --nocapture
cargo test --locked --test deployment sent::browser_ -- --ignored --nocapture
cargo test --locked --test deployment compose::when_a_large_supported_message_is_sent_through_the_published_port -- --ignored --nocapture
