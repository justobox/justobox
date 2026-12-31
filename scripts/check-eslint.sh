#!/usr/bin/env bash
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
eslint=(node tools/lint/node_modules/eslint/bin/eslint.js --config tools/lint/eslint.config.mjs --max-warnings 0)

if [[ ! -f "${eslint[1]}" ]]; then
    echo 'Install the lint dependencies with npm ci --prefix tools/lint --ignore-scripts --omit=optional.' >&2
    exit 1
fi

if [[ "${1:-}" != --staged ]]; then
    "${eslint[@]}" .
    exit
fi

git diff --cached --name-only --diff-filter=ACMRT -z |
    while IFS= read -r -d '' path; do
        case "$path" in
            *.js|*.cjs|*.mjs|*.ts|*.cts|*.mts)
                git show ":0:$path" |
                    "${eslint[@]}" --no-warn-ignored --stdin --stdin-filename "./$path"
                ;;
        esac
    done
