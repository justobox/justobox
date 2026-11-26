#!/usr/bin/env bash
set -euo pipefail

hook="$(cd "$(dirname "$0")/.." && pwd)/scripts/certbot-deploy.sh"
fixture="$(mktemp -d)"
trap 'rm -rf -- "$fixture"' EXIT
export PATH="$fixture:$PATH"
export JULIM_CERTBOT_LINEAGE="$fixture/live mail"
export RENEWED_LINEAGE="$JULIM_CERTBOT_LINEAGE"
export FIXTURE="$fixture"

cat > "$fixture/julim-server" <<'INSTALLER'
#!/usr/bin/env bash
set -eu
[[ "$1" == certificate-install ]]
[[ "$JULIM_TLS_CERT_FILE" == "$JULIM_CERTBOT_LINEAGE/fullchain.pem" ]]
[[ "$JULIM_TLS_KEY_FILE" == "$JULIM_CERTBOT_LINEAGE/privkey.pem" ]]
touch "$FIXTURE/called"
exit "${INSTALL_RESULT:-0}"
INSTALLER
chmod +x "$fixture/julim-server"

bash "$hook"
test -f "$fixture/called"
rm "$fixture/called"

if RENEWED_LINEAGE="$fixture/unrelated" bash "$hook"; then
    exit 1
fi
test ! -e "$fixture/called"

if INSTALL_RESULT=42 bash "$hook"; then
    exit 1
else
    test "$?" -eq 42
fi
test -f "$fixture/called"
