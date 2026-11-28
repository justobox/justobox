#!/usr/bin/env bash
# Verifies that scripts/export-web.mjs (compiled from export-web.mts) publishes
# the complete browser asset folder: manifest, pages, compiled scripts, styles,
# and vendored notices. Run from the repository root. Requires Node.js 18+ and
# the pinned test toolchain (tests/ui/package-lock.json).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
ui="$root/tests/ui"

command -v node >/dev/null 2>&1 || {
  echo "test-export-web.sh: Node.js 18+ is required for the web export." >&2
  exit 1
}
if [ ! -d "$ui/node_modules/typescript" ]; then
  echo "test-export-web.sh: installing the pinned test toolchain from tests/ui/package-lock.json" >&2
  npm ci --prefix "$ui" --ignore-scripts --omit=optional
fi

out="$(mktemp -d)"
trap 'rm -rf -- "$out"' EXIT

node "$root/scripts/export-web.mjs" "$out/web"

for file in \
  manifest.json index.html setup.html setup.js inbox.js inbox.css \
  vendor/alpine.js vendor/LICENSE-alpine.md
do
  test -s "$out/web/$file" || {
    echo "test-export-web.sh: the export is missing $file" >&2
    exit 1
  }
done

# The manifest must route exactly the URLs the deployed server serves.
node -e '
const manifest = require(process.argv[1] + "/manifest.json");
const urls = manifest.assets.map((asset) => asset.url).sort().join(",");
const expected = "/,/assets/alpine.js,/assets/inbox.css,/assets/inbox.js,/assets/setup.js,/setup";
if (urls !== expected) {
  console.error("manifest URLs differ from the served routes: " + urls);
  process.exit(1);
}
' "$out/web"

echo "export-web.mjs publishes the complete browser asset folder."
