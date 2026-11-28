"""Prepare local credentials, then start the Docker Compose foundation."""

import argparse
import os
from pathlib import Path
import secrets
import subprocess

ROOT = Path(__file__).resolve().parents[1]
ROLES = ("bootstrap", "migrator", "runtime")


def restrict_directory(directory):
    if os.name == "nt":
        identity = subprocess.check_output(["whoami"], text=True).strip()
        subprocess.run(
            ["icacls", str(directory), "/inheritance:r", "/grant:r", f"{identity}:(OI)(CI)F"],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    else:
        directory.chmod(0o700)


def prepare_credentials(directory):
    directory.mkdir(parents=True, exist_ok=True)
    restrict_directory(directory)
    files = [directory / role for role in ROLES]
    existing = [path.exists() for path in files]
    if any(existing) and not all(existing):
        raise ValueError("Partial credential set; restore the original secrets before starting")
    if not any(existing):
        for path in files:
            descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(descriptor, "w", encoding="ascii") as output:
                output.write(secrets.token_hex(32))
    for path in files:
        value = path.read_bytes()
        if not 32 <= len(value) <= 1024 or any(byte in value for byte in (b"\n", b"\r", b"\0")):
            raise ValueError("Secrets must be 32-1024 bytes without newlines or NULs")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--secret-directory",
        type=Path,
        default=Path(os.environ.get("JUSTOBOX_SECRET_DIR", ROOT / ".secrets")),
    )
    parser.add_argument("--prepare-only", action="store_true")
    args = parser.parse_args()
    directory = args.secret_directory.resolve()
    prepare_credentials(directory)
    if not args.prepare_only:
        subprocess.run(
            ["docker", "compose", "up", "--build", "--detach", "--wait"],
            cwd=ROOT,
            env=dict(os.environ, JUSTOBOX_SECRET_DIR=str(directory)),
            check=True,
        )


if __name__ == "__main__":
    main()
