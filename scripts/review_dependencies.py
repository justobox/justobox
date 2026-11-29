"""Check the locked crate license selections and preserve their notices."""

import csv
import json
from pathlib import Path
import re
import shutil
import subprocess
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
ALLOWED = {
    "Apache-2.0",
    "Apache-2.0 / MIT",
    "Apache-2.0 OR BSL-1.0",
    "MIT OR Apache-2.0 OR Zlib",
    "Unicode-3.0",
    "(MIT OR Apache-2.0) AND Apache-2.0",
    "Unlicense/MIT",
    "ISC",
    "Apache-2.0 AND ISC",
    "Apache-2.0 OR ISC OR MIT",
    "BSD-3-Clause",
    "MIT",
    "MIT OR Apache-2.0",
    "Apache-2.0 OR MIT",
    "MIT/Apache-2.0",
    "Unlicense OR MIT",
    "Zlib OR Apache-2.0 OR MIT",
    "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
    "(MIT OR Apache-2.0) AND Unicode-3.0",
    "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
    "Apache-2.0 OR BSL-1.0 OR MIT",
    "BSD-2-Clause OR Apache-2.0 OR MIT",
    "(Apache-2.0 OR MIT) AND BSD-3-Clause",
}
WASITE_NOTICE = (
    "https://raw.githubusercontent.com/ardaku/wasite/"
    "0c72934ad329ab4670eb017581640c2d6eceb289/LICENSE_MIT.txt"
)
SUPPLEMENTAL_NOTICES = {
    ("wasite", "0.1.0"): WASITE_NOTICE,
    ("wasite", "1.0.2"): (
        "https://raw.githubusercontent.com/ardaku/wasite/"
        "3f7d6ad926848cd52c8d2142fdb2f43ab01ae8ec/LICENSE_MIT.txt"
    ),
    (
        "jni",
        "0.22.4",
    ): "https://raw.githubusercontent.com/jni-rs/jni-rs/5ae9458a4ec44c5318f37ddc7569c1d4ae8a69e7/LICENSE-MIT",
    (
        "jni-macros",
        "0.22.4",
    ): "https://raw.githubusercontent.com/jni-rs/jni-rs/33045a124105c939d1e2cbdcb5a39e5d868ffa03/LICENSE-MIT",
    (
        "jni-sys-macros",
        "0.4.1",
    ): "https://raw.githubusercontent.com/jni-rs/jni-sys/64d77b7a5f119d7b55b4e2c169a4668067ff59e6/LICENSE-MIT",
}
APACHE_SELECTIONS = {"Apache-2.0", "Apache-2.0 OR BSL-1.0"}
DEFERRED_REVIEW = "Pending upstream clarification"
DEFERRED_PACKAGES = {
    ("objc2-core-foundation", "0.3.2"),
    ("objc2-system-configuration", "0.3.2"),
}
DEFERRED_EXPRESSION = "Zlib OR Apache-2.0 OR MIT"
PACKAGE_SELECTIONS = {
    ("object_store", "0.12.4", "MIT/Apache-2.0"): "Apache-2.0",
}


def selected_terms(declared, package=()):
    if declared not in ALLOWED:
        raise ValueError(f"Unreviewed license expression: {declared}")
    if package in DEFERRED_PACKAGES:
        if declared != DEFERRED_EXPRESSION:
            raise ValueError(f"Unreviewed license change for {' '.join(package)}: {declared}")
        return DEFERRED_REVIEW
    if selected := PACKAGE_SELECTIONS.get((*package, declared)):
        return selected
    return declared_selection(declared)


def declared_selection(declared):
    if declared in APACHE_SELECTIONS:
        return "Apache-2.0"
    if declared in {"BSD-3-Clause", "ISC", "Apache-2.0 AND ISC", "Unicode-3.0"}:
        return declared
    if "AND Unicode-3.0" in declared:
        return "MIT AND Unicode-3.0"
    if declared == "(MIT OR Apache-2.0) AND Apache-2.0":
        return "MIT AND Apache-2.0"
    return "MIT AND BSD-3-Clause" if "AND BSD-3-Clause" in declared else "MIT"


def verify_notices(selected, text):
    if "ISC" in selected and "Permission to use, copy, modify" not in text:
        raise ValueError("ISC grant is missing")
    if "Apache-2.0" in selected and not re.search(r"Apache License\s+Version 2.0", text):
        raise ValueError("Apache grant is missing")
    if "MIT" in selected and "Permission is hereby granted, free of charge" not in text:
        raise ValueError("MIT grant is missing")
    if "Unicode-3.0" in selected and "UNICODE LICENSE V3" not in text:
        raise ValueError("Unicode terms are missing")
    if "BSD-3-Clause" in selected and "Neither the name of the copyright holder" not in text:
        raise ValueError("BSD terms are missing")


def preserve_notices(package, destination):
    directory = Path(package["manifest_path"]).parent
    notices = [
        path
        for path in directory.rglob("*")
        if path.is_file()
        and re.search(
            r"LICENSE|COPYING|NOTICE|COPYRIGHT|AUTHORS|README",
            str(path.relative_to(directory)),
            re.I,
        )
    ]
    destination.mkdir(parents=True, exist_ok=True)
    for notice in notices:
        target = destination / notice.relative_to(directory)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(notice, target)
    if source := SUPPLEMENTAL_NOTICES.get((package["name"], package["version"])):
        with urllib.request.urlopen(source, timeout=30) as response:
            (destination / "LICENSE_MIT.txt").write_bytes(response.read())
        return source
    if not notices:
        raise ValueError(f"No license evidence for {package['name']}")
    return "crates.io archive (checksum in Cargo.lock)"


def source_details(directory):
    vcs = directory / ".cargo_vcs_info.json"
    revision = json.loads(vcs.read_text())["git"]["sha1"] if vcs.exists() else ""
    unsafe_files = sum(
        bool(re.search(r"\bunsafe\b", path.read_text(encoding="utf-8")))
        for path in directory.rglob("*.rs")
    )
    return revision, unsafe_files


def review_package(package):
    name, version = package["name"], package["version"]
    selected = selected_terms(package["license"], (name, version))
    destination = ROOT / "target/third-party/crates" / f"{name}-{version}"
    notice_source = preserve_notices(package, destination)
    text = "\n".join(
        path.read_text(encoding="utf-8") for path in destination.rglob("*") if path.is_file()
    )
    if selected == DEFERRED_REVIEW:
        print(f"Deferred license review for {name} {version}: {DEFERRED_REVIEW}.")
    else:
        verify_notices(selected, text)
    revision, unsafe_files = source_details(Path(package["manifest_path"]).parent)
    return {
        "Component": name,
        "Version": version,
        "Source": f"https://crates.io/crates/{name}/{version}",
        "Repository": package["repository"],
        "Revision": revision,
        "Declared": package["license"],
        "Selected": selected,
        "Obligations": DEFERRED_REVIEW if selected == DEFERRED_REVIEW else "Retain copyright/license notices and attribution/NOTICE; include required Unicode/BSD/ISC/Apache terms; mark Apache changes; no BSD endorsement",
        "NoticeSource": notice_source,
        "RustFilesMentioningUnsafe": unsafe_files,
    }


def main():
    result = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    packages = sorted(
        json.loads(result.stdout)["packages"], key=lambda p: (p["name"], p["version"])
    )
    rows = [review_package(package) for package in packages if package["source"]]
    (ROOT / "target/third-party").mkdir(parents=True, exist_ok=True)
    with (ROOT / "target/third-party/crates.csv").open("w", newline="", encoding="utf-8") as output:
        writer = csv.DictWriter(output, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)
    print(f"Reviewed {len(rows)} locked dependencies; see inventory for license selections and deferred reviews.")


if __name__ == "__main__":
    main()
