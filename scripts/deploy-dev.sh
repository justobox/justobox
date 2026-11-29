#!/usr/bin/env bash
set -euo pipefail

: "${DEV_SSH_HOST:?Set DEV_SSH_HOST in the dev environment}"
: "${DEV_SSH_USER:?Set DEV_SSH_USER in the dev environment}"
: "${DEV_SSH_PRIVATE_KEY:?Set DEV_SSH_PRIVATE_KEY in the dev environment}"
: "${DEV_SSH_KNOWN_HOSTS:?Set DEV_SSH_KNOWN_HOSTS in the dev environment}"
umask 077
ssh_dir="$(mktemp -d)"
trap 'rm -rf -- "$ssh_dir"' EXIT
printf '%s\n' "$DEV_SSH_PRIVATE_KEY" > "$ssh_dir/key"
printf '%s\n' "$DEV_SSH_KNOWN_HOSTS" > "$ssh_dir/known_hosts"
unset DEV_SSH_PRIVATE_KEY DEV_SSH_KNOWN_HOSTS

export ANSIBLE_HOST_KEY_CHECKING=true
export ANSIBLE_SSH_COMMON_ARGS="-o StrictHostKeyChecking=yes -o GlobalKnownHostsFile=/dev/null -o UserKnownHostsFile=$ssh_dir/known_hosts -o IdentitiesOnly=yes -o BatchMode=yes"
"$RUNNER_TEMP/ansible/bin/ansible-playbook" -i ansible/inventory.dev.yml \
    --private-key "$ssh_dir/key" ansible/update-dev.yml \
    -e "justobox_bundle=$RUNNER_TEMP/justobox-dev"
