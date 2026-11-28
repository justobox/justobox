#!/usr/bin/env bash
set -euo pipefail

# The TypeScript check also installs the pinned toolchain that the export,
# release, and HTTP acceptance scripts below rely on, so it must run first on
# a clean checkout.
bash scripts/check-web-typescript.sh
bash scripts/test-export-web.sh
bash scripts/test-release-linux.sh
rustup component add clippy
cargo build --locked --bin justobox-server
node tests/ui/http.mjs
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
