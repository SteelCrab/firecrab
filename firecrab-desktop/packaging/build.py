#!/usr/bin/env python3
"""Check the exact shipping features and build the two native executables."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

from screen import check

APP = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(APP.parent / "scripts"))
import release_compliance as compliance

# The test jobs also exercise linux-tray. A change here affects both shipping and notices.
LINUX_FEATURES = ("linux-tray",)
HOSTS = ("aarch64-apple-darwin", "x86_64-pc-windows-msvc",
         "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu")
GUESTS = ("aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl")


def version():
    return tomllib.loads((APP / "Cargo.toml").read_text())["package"]["version"]


def notices(out, root, targets, features):
    metadata = []
    for target in targets:
        command = ["cargo", "metadata", "--format-version", "1", "--locked",
                   "--filter-platform", target, *features]
        metadata.append(json.loads(subprocess.check_output(command, cwd=root)))
    runtime, build = compliance.merge_cargo_sets(metadata)
    records, tools = compliance.cargo_records(metadata, runtime, build)
    problems = compliance.validate_runtime(records)
    if problems:
        raise SystemExit("\n".join(problems))
    for record in records:
        if record["name"] == "option-ext":
            record["source"] = f"https://crates.io/api/v1/crates/option-ext/{record['version']}/download"
    text = compliance.render_notices(records, tools)
    extras = ["rust-std.txt"]
    if root == APP:
        extras.append("assets.txt")
    elif root.name != "fc-wire":
        extras.append("musl.txt")
    for file in extras:
        text += "\n" + (APP / "packaging" / file).read_text(encoding="utf-8")
    out.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(APP.parent / "LICENSE", out / "LICENSE")
    (out / "THIRD_PARTY_NOTICES").write_text(text, encoding="utf-8")
    print(f"{root.name} {', '.join(targets)}: {len(records)} runtime dependencies")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--notices-only", choices=HOSTS, metavar="TARGET")
    args = parser.parse_args()
    target = Path(os.environ.get("CARGO_TARGET_DIR", APP / "target")).resolve()
    host = args.notices_only
    if not host:
        screen_dir = Path(os.environ["FC_SCREEN_DIR"]).resolve()
        check(screen_dir)
        os.environ["FC_SCREEN_DIR"] = str(screen_dir)
        info = subprocess.check_output(["rustc", "-vV"], cwd=APP, text=True)
        host = next(line.split()[1] for line in info.splitlines() if line.startswith("host:"))
        if host not in HOSTS:
            raise SystemExit(f"Unsupported package target {host}")
    features = []
    if "linux" in host and LINUX_FEATURES:
        features = ["--features", ",".join(LINUX_FEATURES)]
    licenses = target / "notices"
    notices(licenses, APP, [host], features)
    for name in ("fc-screen", "fc-window", "fc-wire"):
        notices(licenses / name, APP / name, GUESTS, [])
    if not args.notices_only:
        extra = ["--example", "firecrab_macos"] if host.endswith("-apple-darwin") else []
        subprocess.run(["cargo", "build", "--release", "--locked", "--bins", *extra,
                        "--target-dir", target, *features], cwd=APP, check=True)


if __name__ == "__main__":
    main()
