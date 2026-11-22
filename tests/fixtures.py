"""Reusable deployment fixtures; every database fixture owns disposable resources."""

import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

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


class ComposeStack:
    def __init__(self, overrides=()):
        self.deployment = Deployment()
        self.project = "julim-test-" + secrets.token_hex(6)
        self.files = [ROOT / "compose.yaml", *(ROOT / name for name in overrides)]
        self.environment = dict(
            os.environ,
            JULIM_SECRET_DIR=str(self.deployment.directory),
            JULIM_HTTP_PORT="0",
            JULIM_SMTP_PORT="0",
            COMPOSE_FILE=os.pathsep.join(map(str, self.files)),
        )

    def compose(self, *args, capture=False, input=None):
        return subprocess.run(
            [
                "docker",
                "compose",
                "--project-name",
                self.project,
                *(part for file in self.files for part in ("--file", str(file))),
                *args,
            ],
            cwd=ROOT,
            env=self.environment,
            check=True,
            text=True,
            input=input,
            stdout=subprocess.PIPE if capture else None,
        ).stdout

    def start(self):
        subprocess.run(
            self.deployment.command,
            cwd=ROOT,
            check=True,
            env=dict(self.environment, COMPOSE_PROJECT_NAME=self.project),
        )

    def close(self):
        try:
            self.compose("down", "--volumes", "--remove-orphans")
        finally:
            self.deployment.close()

    def sql(self, query):
        return self.compose(
            "exec",
            "-T",
            "db",
            "psql",
            "-U",
            "julim_bootstrap",
            "-d",
            "julim",
            "-v",
            "ON_ERROR_STOP=1",
            "-Atc",
            query,
            capture=True,
        )

    def readiness(self):
        port = self.compose("port", "app", "8080", capture=True).strip().rsplit(":", 1)[1]
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/ready", timeout=10) as response:
                return response.status, response.read().decode()
        except urllib.error.HTTPError as error:
            with error:
                return error.code, error.read().decode()
        except (OSError, urllib.error.URLError):
            return None, ""

    def wait_until_readiness_is(self, expected):
        deadline = time.monotonic() + 60
        last = None
        while time.monotonic() < deadline:
            last, body = self.readiness()
            if last == expected:
                return body
            time.sleep(0.3)
        raise AssertionError(f"Readiness did not become {expected}; last status: {last}")

    def replace_container(self, service):
        self.compose("up", "--detach", "--force-recreate", "--no-deps", service)
        self.wait_until_readiness_is(200)
