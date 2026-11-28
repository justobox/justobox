#!/usr/bin/env bash
set -euo pipefail

bash scripts/test-release-linux.sh
rustup component add clippy
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
