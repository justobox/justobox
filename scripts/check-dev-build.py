import json
import sys

build = json.load(sys.stdin)
workflow_id, repository, *manual_ref = sys.argv[1:]
main_push = build["event"] == "push" and build["head_branch"] == "main"
manual_build = (
    build["event"] == "workflow_dispatch"
    and [build["head_branch"], build["head_sha"]] == manual_ref
)
if not (
    build["workflow_id"] == int(workflow_id)
    and (main_push or manual_build)
    and build["conclusion"] == "success"
    and (build["head_repository"] or {}).get("full_name") == repository
):
    expected = "a push to main"
    if manual_ref:
        expected += " or a manual build for the selected branch commit"
    sys.exit(f"Select a successful Ubuntu binary build in this repository for {expected}.")
