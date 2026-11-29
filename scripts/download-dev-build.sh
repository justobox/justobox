#!/usr/bin/env bash
set -euo pipefail

[[ $BUILD_RUN_ID =~ ^[0-9]+$ ]] || { echo "Enter a numeric build run ID." >&2; exit 1; }
workflow="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/linux-build.yml" --jq .id)"
build="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$BUILD_RUN_ID")"
manual_ref=()
if [[ $GITHUB_EVENT_NAME == workflow_dispatch && $GITHUB_REF_TYPE == branch ]]; then
    manual_ref=("$GITHUB_REF_NAME" "$GITHUB_SHA")
fi
python3 scripts/check-dev-build.py "$workflow" "$GITHUB_REPOSITORY" "${manual_ref[@]}" <<< "$build"
if [[ $GITHUB_EVENT_NAME == workflow_run ]]; then
    latest="$(gh run list --repo "$GITHUB_REPOSITORY" --workflow linux-build.yml \
        --branch main --event push --status success --limit 1 --json databaseId --jq '.[0].databaseId')"
    if [[ $BUILD_RUN_ID != "$latest" ]]; then
        echo "Skipping this automatic deployment because a newer main build succeeded."
        exit 0
    fi

    build_sha="$(jq -er .head_sha <<< "$build")"
    merged="$(gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/commits/$build_sha/pulls" |
        python3 scripts/check-dev-merge.py "$build_sha")"
    if [[ $merged != true ]]; then
        echo "Skipping automatic deployment because this build is not a pull request merge into main."
        exit 0
    fi
fi

bundle="$RUNNER_TEMP/justobox-dev"
gh run download "$BUILD_RUN_ID" --repo "$GITHUB_REPOSITORY" --name justobox-dev --dir "$bundle"
cd "$bundle"
archive=justobox-server-ubuntu-24.04-x86_64.tar.gz
sha256sum -c "$archive.sha256"
tar -xzf "$archive"
echo 'ready=true' >> "$GITHUB_OUTPUT"
