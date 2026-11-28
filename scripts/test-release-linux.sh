#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/release-linux.sh"
fixture="$(mktemp -d)"
trap 'rm -rf -- "$fixture"' EXIT
cd "$fixture"
mkdir -p bin
export PATH="$fixture/bin:$PATH"

cat > bin/cargo <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$*" == 'build --locked --release --bin justobox-server' ]]
mkdir -p target/release
# A shebang keeps the fixture binary executable under MSYS /tmp (noacl), where
# the mode bit alone cannot survive the archive round-trip on Windows hosts.
printf '#!/bin/sh\nbinary\n' > target/release/justobox-server
chmod +x target/release/justobox-server
MOCK
cat > bin/python3 <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$*" == scripts/review_dependencies.py ]]
mkdir -p target/third-party/crates
printf 'inventory\n' > target/third-party/crates.csv
printf 'notice\n' > target/third-party/crates/LICENSE
MOCK
cat > bin/node <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$1" == scripts/export-web.mjs && "$2" == target/web-export ]]
mkdir -p target/web-export/vendor
printf 'manifest\n' > target/web-export/manifest.json
printf 'page\n' > target/web-export/index.html
printf 'alpine\n' > target/web-export/vendor/alpine.js
printf 'notice\n' > target/web-export/vendor/LICENSE-alpine.md
MOCK
cat > bin/npm <<'MOCK'
#!/usr/bin/env bash
echo "test-release-linux.sh: the pinned toolchain should already be installed" >&2
exit 1
MOCK
chmod +x bin/cargo bin/python3 bin/node bin/npm

bash "$script"
cd target/linux-release
archive=justobox-server-ubuntu-24.04-x86_64.tar.gz
sha256sum --check "$archive.sha256"
tar -xf "$archive"
test -x justobox-server
test -s web/manifest.json
test -s web/index.html
test -s web/vendor/alpine.js
test -s web/vendor/LICENSE-alpine.md
test -s third-party/crates.csv
test -s third-party/crates/LICENSE
