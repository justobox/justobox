"""Refresh exact-revision OS package inventories from the pinned build/runtime images."""

from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
IMAGES = {
    "debian-bookworm-slim": "debian@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e",
    "nginx-1.30.8": "nginx@sha256:755983e0e0e568e4c86297cc91485d7a6f9fb73e42d8a19cdba3eac9e8b8cfc9",
    "postgres-18.3": "postgres@sha256:78481659c47e862334611ccdaf7c369c986b3046da9857112f3b309114a65fb4",
    "rust-1.93.1": "rust@sha256:c38b1b917cb749e50aea7dd6e87f6e315d62a4bc84e38d63f5eb8b1908db1b9a",
}


def main():
    for name, image in IMAGES.items():
        result = subprocess.run(
            [
                "docker",
                "run",
                "--rm",
                "--network",
                "none",
                "--mount",
                f"type=bind,source={ROOT / 'scripts/image-inventory.sh'},target=/inventory.sh,readonly",
                image,
                "bash",
                "/inventory.sh",
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        if "MISSING" in result.stdout:
            raise ValueError(f"Missing copyright evidence in {name}")
        destination = ROOT / "target/third-party/images"
        destination.mkdir(parents=True, exist_ok=True)
        (destination / f"{name}.tsv").write_text(result.stdout, encoding="utf-8")


if __name__ == "__main__":
    main()
