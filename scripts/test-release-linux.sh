#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/release-linux.sh"
fixture="$(mktemp -d)"
trap 'rm -rf -- "$fixture"' EXIT
cd "$fixture"
mkdir -p bin crates/server/web/vendor
export PATH="$fixture/bin:$PATH"

cat > bin/cargo <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$*" == 'build --locked --release --bin justobox-server' ]]
mkdir -p target/release
printf 'binary\n' > target/release/justobox-server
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
chmod +x bin/cargo bin/python3
printf 'web notice\n' > crates/server/web/vendor/LICENSE

bash "$script"
cd target/linux-release
archive=justobox-server-ubuntu-24.04-x86_64.tar.gz
sha256sum --check "$archive.sha256"
tar -xf "$archive"
test -x justobox-server
test -s third-party/crates.csv
test -s third-party/crates/LICENSE
test -s third-party/web/LICENSE
