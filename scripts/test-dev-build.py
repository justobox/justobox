import json
from pathlib import Path
import subprocess
import sys
import unittest


class DeploymentBuildTests(unittest.TestCase):
    def test_deployment_accepts_only_verified_builds_for_the_selected_branch(self):
        build = {
            "workflow_id": 7,
            "event": "push",
            "head_branch": "main",
            "head_sha": "selected-commit",
            "conclusion": "success",
            "head_repository": {"full_name": "owner/repo"},
        }
        script = Path(__file__).with_name("check-dev-build.py")

        cases = [
            ({}, [], 0),
            ({"event": "workflow_dispatch", "head_branch": "dev"}, ["dev", "selected-commit"], 0),
            ({"event": "workflow_dispatch", "head_branch": "dev"}, ["other", "selected-commit"], 1),
            ({"event": "workflow_dispatch", "head_branch": "dev"}, [], 1),
            ({"event": "workflow_dispatch", "head_branch": "dev", "conclusion": "failure"}, ["dev", "selected-commit"], 1),
            (
                {"event": "workflow_dispatch", "head_branch": "dev", "head_sha": "other-commit"},
                ["dev", "selected-commit"],
                1,
            ),
            ({"head_branch": "feature"}, [], 1),
            ({"event": "pull_request"}, [], 1),
            ({"conclusion": "failure"}, [], 1),
            ({"workflow_id": 8}, [], 1),
            ({"head_repository": {"full_name": "fork/repo"}}, [], 1),
        ]
        for change, manual_branch, expected in cases:
            with self.subTest(change=change, manual_branch=manual_branch):
                result = subprocess.run(
                    [sys.executable, str(script), "7", "owner/repo", *manual_branch],
                    input=json.dumps(build | change),
                    text=True,
                    capture_output=True,
                )
                self.assertEqual(result.returncode, expected, result.stderr)


    def test_automatic_deploy_requires_the_exact_merged_main_commit(self):
        merged = {
            "merged_at": "2026-01-01T00:00:00Z",
            "base": {"ref": "main"},
            "merge_commit_sha": "built-commit",
        }
        script = Path(__file__).with_name("check-dev-merge.py")
        cases = [
            ([[], [merged]], "true"),
            ([[]], "false"),
            ([[merged | {"merged_at": None}]], "false"),
            ([[merged | {"base": {"ref": "dev"}}]], "false"),
            ([[merged | {"merge_commit_sha": "other-commit"}]], "false"),
        ]
        for pages, expected in cases:
            with self.subTest(pages=pages):
                result = subprocess.run(
                    [sys.executable, str(script), "built-commit"],
                    input=json.dumps(pages),
                    text=True,
                    capture_output=True,
                    check=True,
                )
                self.assertEqual(result.stdout.strip(), expected)


if __name__ == "__main__":
    unittest.main()
