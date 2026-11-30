#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

npm ci --prefix tests/ui --ignore-scripts --omit=optional
npm exec --offline --prefix tests/ui -- playwright install --with-deps chromium
cargo test --locked --test deployment browser::mailbox_then_browser -- --ignored --nocapture
cargo test --locked --test deployment sent::browser_ -- --ignored --nocapture
cargo test --locked --test deployment compose::when_a_supported_message_exceeds_the_old_proxy_limit_it_can_be_sent -- --ignored --nocapture
