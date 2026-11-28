#!/usr/bin/env bash
set -euo pipefail

# Fail before any expensive step when the export toolchain is unusable.
root="$(cd "$(dirname "$0")/.." && pwd)"
ui="$root/tests/ui"
command -v node >/dev/null 2>&1 || {
  echo "release-linux.sh: Node.js 18+ is required to export the web assets." >&2
  echo "  Install Node.js, or see docs/testing.md for the full command list." >&2
  exit 1
}
if [ ! -d "$ui/node_modules/typescript" ]; then
  echo "release-linux.sh: installing the pinned test toolchain from tests/ui/package-lock.json" >&2
  npm ci --prefix "$ui" --ignore-scripts --omit=optional
fi
node scripts/export-web.mjs target/web-export

cargo build --locked --release --bin justobox-server
python3 scripts/review_dependencies.py

staging="$(mktemp -d)"
trap 'rm -rf -- "$staging"' EXIT
mkdir -p "$staging/third-party"
install -m 755 target/release/justobox-server "$staging/justobox-server"
cp -R target/web-export "$staging/web"
cp -R target/third-party/{crates,crates.csv} "$staging/third-party/"

archive=justobox-server-ubuntu-24.04-x86_64.tar.gz
tar -czf "$staging/$archive" -C "$staging" justobox-server web third-party
(
    cd "$staging"
    sha256sum "$archive" > "$archive.sha256"
)
mkdir -p target/linux-release
mv -- "$staging/$archive" "$staging/$archive.sha256" target/linux-release/
