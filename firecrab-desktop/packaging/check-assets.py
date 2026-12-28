#!/usr/bin/env python3
"""Match the unique download slots used by the release page."""

from pathlib import Path
import re
import sys
import tomllib


def check(folder):
    version = tomllib.loads((Path(__file__).parents[1] / "Cargo.toml").read_text())["package"]["version"]
    expected = {
        r"^whats-new\.json$": "whats-new.json",
        r"(?:arm64|aarch64|universal).*\.dmg$": "firecrab-desktop-aarch64-macos.dmg",
        r"(?:amd64|x86_64).*\.deb$": f"firecrab-desktop_{version}_amd64.deb",
        r"(?:arm64|aarch64).*\.deb$": f"firecrab-desktop_{version}_arm64.deb",
        r"(?:amd64|x86_64).*\.rpm$": f"firecrab-desktop-{version}-1.x86_64.rpm",
        r"(?:arm64|aarch64).*\.rpm$": f"firecrab-desktop-{version}-1.aarch64.rpm",
        r"(?:amd64|x86_64|x64).*\.msi$": "firecrab-desktop-x86_64-windows.msi",
    }
    names = [f.name for f in folder.iterdir() if f.is_file() and f.stat().st_size]
    for pattern, wanted in expected.items():
        matches = [name for name in names if re.search(pattern, name, re.I)]
        if matches != [wanted]:
            raise SystemExit(f"Expected only {wanted}, found {matches}")
    print("Verified all six desktop downloads and release news")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
