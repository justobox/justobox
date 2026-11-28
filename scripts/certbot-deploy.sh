#!/usr/bin/env bash
set -eu

if [[ -z "${JUSTOBOX_CERTBOT_LINEAGE:-}" || "${RENEWED_LINEAGE:-}" != "$JUSTOBOX_CERTBOT_LINEAGE" ]]; then
    echo 'Unexpected Certbot renewal lineage' >&2
    exit 1
fi

export JUSTOBOX_TLS_CERT_FILE="$RENEWED_LINEAGE/fullchain.pem"
export JUSTOBOX_TLS_KEY_FILE="$RENEWED_LINEAGE/privkey.pem"
exec justobox-server certificate-install
