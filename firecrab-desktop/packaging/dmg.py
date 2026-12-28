#!/usr/bin/env python3
"""Create an Apple Silicon disk image. Only release CI receives signing credentials."""

import argparse
import base64
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time


def run(*command):
    if subprocess.run(command).returncode:
        raise SystemExit(f"{command[0]} failed")


def signer(stage):
    cert = os.environ.get("MACOS_CERTIFICATE_P12")
    if not cert:
        return ["--sign", "-"]
    if not all(os.environ.get(key) for key in (
            "MACOS_CERTIFICATE_PASSWORD", "APPLE_ID", "APPLE_TEAM_ID", "APPLE_APP_PASSWORD")):
        raise SystemExit("Incomplete Developer ID and notary configuration")
    keychain = stage / "signing.keychain-db"
    archive = stage / "certificate.p12"
    archive.write_bytes(base64.b64decode(cert))
    key = secrets.token_hex(32)
    run("security", "create-keychain", "-p", key, keychain)
    run("security", "unlock-keychain", "-p", key, keychain)
    run("security", "import", archive, "-k", keychain, "-P",
        os.environ["MACOS_CERTIFICATE_PASSWORD"], "-T", "/usr/bin/codesign")
    run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
        "-s", "-k", key, keychain)
    identities = subprocess.check_output(
        ["security", "find-identity", "-v", "-p", "codesigning", keychain], text=True)
    matches = [line.split()[1] for line in identities.splitlines()
               if "Developer ID Application:" in line and os.environ["APPLE_TEAM_ID"] in line]
    if len(matches) != 1:
        raise SystemExit("Expected one Developer ID Application certificate for this team")
    return ["--keychain", keychain, "--timestamp", "--sign", matches[0]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--profile", choices=("release", "debug"), default="release")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    dmg = args.out.resolve() / "firecrab-desktop-aarch64-macos.dmg"
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        run(Path(__file__).with_name("macos.sh").resolve(), stage, args.profile)
        folder = stage / "image"
        folder.mkdir()
        app = (stage / "Firecrab.app").rename(folder / "Firecrab.app")
        (folder / "Applications").symlink_to("/Applications")
        sign = signer(stage)
        library = app / "Contents/Frameworks/Firecrab.dylib"
        helper = app / "Contents/Helpers/Firecrab App.app"
        terminal = app / "Contents/MacOS/firecrab-ui"
        for item in (library, helper, terminal, app):
            # Developer ID gives both executables and the shared library the
            # same team. Local ad hoc builds have no team for dyld to match.
            development = sign == ["--sign", "-"] and item in (helper, app)
            options = [] if development else ["--options", "runtime"]
            run("codesign", "--force", *options, *sign, item)
        for attempt in range(3):
            result = subprocess.run(["hdiutil", "create", "-quiet", "-volname", "Firecrab",
                                     "-srcfolder", folder, "-fs", "HFS+", "-format", "UDZO",
                                     "-ov", dmg])
            if not result.returncode:
                break
            if attempt == 2:
                raise SystemExit("Could not create the disk image")
            time.sleep(5)
        if os.environ.get("MACOS_CERTIFICATE_P12"):
            run("codesign", "--force", *sign, dmg)
            run("xcrun", "notarytool", "submit", dmg, "--wait",
                "--apple-id", os.environ["APPLE_ID"], "--team-id", os.environ["APPLE_TEAM_ID"],
                "--password", os.environ["APPLE_APP_PASSWORD"])
            run("xcrun", "stapler", "staple", dmg)
            run("xcrun", "stapler", "validate", dmg)
    print(dmg)


if __name__ == "__main__":
    main()
