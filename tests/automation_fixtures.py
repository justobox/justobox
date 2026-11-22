"""Fixtures for Python credential-automation unit tests; no application scenarios."""

from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
ROLES = ("bootstrap", "migrator", "runtime")


class Deployment:
    def __init__(self):
        self.temporary = tempfile.TemporaryDirectory(prefix=".test-secrets-", dir=ROOT)
        self.directory = Path(self.temporary.name)
        self.command = [
            sys.executable,
            str(ROOT / "scripts/start.py"),
            "--secret-directory",
            str(self.directory),
        ]

    def prepare(self):
        return subprocess.run(self.command + ["--prepare-only"], capture_output=True, text=True)

    def secrets(self):
        return [(self.directory / role).read_bytes() for role in ROLES]

    def close(self):
        self.temporary.cleanup()
