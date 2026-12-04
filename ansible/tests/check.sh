#!/usr/bin/env bash
set -euo pipefail
if [[ "${JUSTOBOX_VALIDATION_DISPOSABLE:-}" != 1 || ! -f /.dockerenv ]]; then
    echo 'Run only in a disposable Docker container with JUSTOBOX_VALIDATION_DISPOSABLE=1 and NET_ADMIN.' >&2
    exit 1
fi
cd "$(dirname "$0")/../.."
playbook="${ANSIBLE_PLAYBOOK:-ansible-playbook}"
log="$(mktemp)"
cleanup() {
    nft delete table inet fixture_foreign 2>/dev/null || true
    rm -f -- "$log"
}
trap cleanup EXIT

preflight() {
    "$playbook" ansible/tests/preflight.yml -e @ansible/tests/fixture.yml "$@"
}

reject() {
    if preflight -e "$1" >"$log" 2>&1; then
        echo 'Unsafe inventory unexpectedly passed preflight' >&2
        cat "$log" >&2
        exit 1
    fi
    grep -q "$2" "$log"
}

preflight
preflight -e '{"justobox_storage_backend":"external","justobox_rustfs_url":"","justobox_rustfs_sha256":"","justobox_rustfs_review":"","justobox_rustfs_access_key":"","justobox_rustfs_secret_key":"","justobox_s3_endpoint":"https://s3.example.test","justobox_s3_access_key":"fixture","justobox_s3_secret_key":"fixture+/="}'
reject '{"justobox_storage_backend":"external","justobox_s3_endpoint":"http://s3.example.test","justobox_s3_access_key":"fixture","justobox_s3_secret_key":"fixture"}' 'censored'
preflight -e '{"ansible_distribution":"Ubuntu","ansible_distribution_version":"24.04"}'
preflight -e '{"ansible_distribution":"Ubuntu","ansible_distribution_version":"26.04"}'
preflight -e '{"justobox_rustfs_source": "/tmp/reviewed-rustfs", "justobox_rustfs_url": ""}'
reject '{"justobox_rustfs_source": "/tmp/reviewed-rustfs"}' 'Require a reviewed managed RustFS artifact'
preflight -e '{"justobox_web_hostname": "dev.example.test", "justobox_mail_hostname": "dev.example.test"}'
preflight -e '{"justobox_allow_public_access":true,"justobox_client_networks":["0.0.0.0/0","::/0"]}'
reject '{"justobox_client_networks":["0.0.0.0/0"]}' 'Public client networks require'
reject '{"justobox_admin_networks":["not-a-network"]}' 'does not appear to be an IPv4 or IPv6 network'
reject '{"justobox_web_hostname":"bad;hostname"}' 'Supply supported OS'
reject '{"justobox_runtime_password":"short"}' 'censored'
reject '{"justobox_migrator_password":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}' 'censored'
reject '{"justobox_binary_sha256":"missing"}' 'Supply supported OS'
reject '{"ansible_distribution":"Ubuntu","ansible_distribution_version":"22.04"}' 'Supply supported OS'
"$playbook" -i ansible/inventory.example.yml ansible/site.yml --syntax-check
"$playbook" -i ansible/inventory.dev.yml ansible/update-dev.yml --syntax-check
DEV_SSH_HOST=deploy.example.test DEV_SSH_USER=deploy_fixture \
    "$playbook" -i ansible/inventory.dev.yml ansible/tests/dev_inventory.yml
"$playbook" ansible/tests/firewall_preflight.yml
nft add table inet fixture_foreign
if "$playbook" ansible/tests/firewall_preflight.yml >"$log" 2>&1; then
    echo 'Existing foreign firewall unexpectedly accepted' >&2
    exit 1
fi
grep -q 'Existing firewall policies require operator reconciliation' "$log"
nft delete table inet fixture_foreign
"$playbook" ansible/tests/validate.yml
"$playbook" ansible/tests/lifecycle.yml
bash scripts/test-certbot-deploy.sh
