#!/usr/bin/env bash
set -euo pipefail

cargo build --locked --release --bin justobox-server
python3 scripts/review_dependencies.py

staging="$(mktemp -d)"
trap 'rm -rf -- "$staging"' EXIT
mkdir -p "$staging/third-party"
install -m 755 target/release/justobox-server "$staging/justobox-server"
cp -R target/third-party/{crates,crates.csv} "$staging/third-party/"
cp -R crates/server/web/vendor "$staging/third-party/web"

archive=justobox-server-ubuntu-24.04-x86_64.tar.gz
tar -czf "$staging/$archive" -C "$staging" justobox-server third-party
(
    cd "$staging"
    sha256sum "$archive" > "$archive.sha256"
)
mkdir -p target/linux-release
mv -- "$staging/$archive" "$staging/$archive.sha256" target/linux-release/
