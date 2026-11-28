#!/usr/bin/env bash
# Strict type check for first-party TypeScript sources and verification that the
# committed compiled output still matches those sources. Run from the repository
# root. Requires Node.js 18+ and the pinned test toolchain (tests/ui/package-lock.json).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
ui="$root/tests/ui"

command -v node >/dev/null 2>&1 || {
  echo "check-web-typescript.sh: Node.js 18+ is required for the TypeScript checks." >&2
  echo "  Install Node.js, or see docs/testing.md for the full command list." >&2
  exit 1
}
if [ ! -d "$ui/node_modules/typescript" ]; then
  echo "check-web-typescript.sh: installing the pinned test toolchain from tests/ui/package-lock.json" >&2
  npm ci --prefix "$ui" --ignore-scripts --omit=optional
fi

cd "$ui"
npm run --silent typecheck

out="$(mktemp -d)"
trap 'rm -rf -- "$out"' EXIT
npx tsc -p . --outDir "$out/runner" >/dev/null
npx tsc -p ../../crates/server/web --outDir "$out/web" >/dev/null

status=0
compare() {
  if ! cmp --silent <(tr -d '\r' <"$1") <(tr -d '\r' <"$2"); then
    echo "check-web-typescript.sh: $2 does not match its TypeScript source." >&2
    echo "  Regenerate the committed output with: cd tests/ui && npm run build" >&2
    status=1
  fi
}
compare "$out/runner/inbox.mjs" "$ui/inbox.mjs"
compare "$out/web/inbox.js" "$root/crates/server/web/inbox.js"
compare "$out/web/setup.js" "$root/crates/server/web/setup.js"
if [ "$status" -eq 0 ]; then
  echo "TypeScript sources type-check and the committed output is current."
fi
exit "$status"
