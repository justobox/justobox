#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

docker run --rm --cap-add NET_ADMIN \
    --mount "type=bind,source=$PWD,target=/workspace,readonly" \
    --workdir /workspace \
    --env JUSTOBOX_VALIDATION_DISPOSABLE=1 \
    debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e \
    bash -euc '
        apt-get update
        apt-get install -y --no-install-recommends ca-certificates netbase nginx nftables openssl python3-venv
        python3 -m venv /opt/ansible
        /opt/ansible/bin/pip install -r ansible/requirements.txt
        export PATH="/opt/ansible/bin:$PATH"
        bash ansible/tests/check.sh
    '
