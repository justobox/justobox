import json
from pathlib import Path
import subprocess
import sys
import unittest


class DeploymentBuildTests(unittest.TestCase):
    def test_only_successful_main_push_builds_from_this_repository_are_accepted(self):
        build = {
            "workflow_id": 7,
            "event": "push",
            "head_branch": "main",
            "conclusion": "success",
            "head_repository": {"full_name": "owner/repo"},
        }
        script = Path(__file__).with_name("check-dev-build.py")

        cases = [
            ({}, 0),
            ({"head_branch": "feature"}, 1),
            ({"event": "pull_request"}, 1),
            ({"conclusion": "failure"}, 1),
            ({"workflow_id": 8}, 1),
            ({"head_repository": {"full_name": "fork/repo"}}, 1),
        ]
        for change, expected in cases:
            with self.subTest(change=change):
                result = subprocess.run(
                    [sys.executable, str(script), "7", "owner/repo"],
                    input=json.dumps(build | change),
                    text=True,
                    capture_output=True,
                )
                self.assertEqual(result.returncode, expected, result.stderr)


if __name__ == "__main__":
    unittest.main()
