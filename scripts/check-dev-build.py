import json
import sys

build = json.load(sys.stdin)
workflow_id, repository = sys.argv[1:]
if not (
    build["workflow_id"] == int(workflow_id)
    and build["event"] == "push"
    and build["head_branch"] == "main"
    and build["conclusion"] == "success"
    and (build["head_repository"] or {}).get("full_name") == repository
):
    sys.exit("Select a successful Ubuntu binary build for a push to this repository's main branch.")
