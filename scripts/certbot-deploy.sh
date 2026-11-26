#!/usr/bin/env bash
set -eu

if [[ -z "${JULIM_CERTBOT_LINEAGE:-}" || "${RENEWED_LINEAGE:-}" != "$JULIM_CERTBOT_LINEAGE" ]]; then
    echo 'Unexpected Certbot renewal lineage' >&2
    exit 1
fi

export JULIM_TLS_CERT_FILE="$RENEWED_LINEAGE/fullchain.pem"
export JULIM_TLS_KEY_FILE="$RENEWED_LINEAGE/privkey.pem"
exec julim-server certificate-install
