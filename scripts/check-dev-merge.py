import json
import sys

pages = json.load(sys.stdin)
build_sha = sys.argv[1]
merged = any(
    pull["merged_at"] is not None
    and pull["base"]["ref"] == "main"
    and pull["merge_commit_sha"] == build_sha
    for page in pages
    for pull in page
)
print("true" if merged else "false")
