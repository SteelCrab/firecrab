#!/usr/bin/env python3
"""Check the package layouts on a Unix host without installing anything."""

import os
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from unittest.mock import patch

import build

HERE = Path(__file__).resolve().parent
NOTICES = {prefix + name
           for prefix in ("", "fc-screen/", "fc-window/", "fc-wire/")
           for name in ("LICENSE", "THIRD_PARTY_NOTICES")}
PROGRAMS = {"firecrab-desktop", "firecrab-ui"}


def fixture(folder, names):
    for name in names:
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"test")


def screen_directory(folder):
    relative = os.path.relpath(folder)
    with (patch.dict(os.environ, FC_SCREEN_DIR=relative),
          patch("sys.argv", ["build.py"]),
          patch.object(build, "check") as check,
          patch.object(build, "notices"),
          patch.object(subprocess, "check_output", return_value="host: aarch64-apple-darwin"),
          patch.object(subprocess, "run") as cargo):
        build.main()
        check.assert_called_once_with(folder.resolve())
        cargo.assert_called_once()
        command = cargo.call_args.args[0]
        assert command[command.index("--example") + 1] == "firecrab_macos"
        assert os.environ["FC_SCREEN_DIR"] == str(folder.resolve())


def linux(folder):
    fixture(folder / "release", PROGRAMS)
    fixture(folder / "notices", NOTICES)
    for cpu, deb in [("x86_64", "amd64"), ("aarch64", "arm64")]:
        env = dict(os.environ, STAGE_ONLY="1", PACKAGE_ARCH=cpu, CARGO_TARGET_DIR=str(folder))
        stage = Path(subprocess.check_output([HERE / "linux.sh", folder], env=env, text=True).strip())
        control = (stage / "control").read_text()
        spec = (stage / "firecrab-desktop.spec").read_text()
        assert f"Architecture: {deb}\n" in control and "libayatana-appindicator3-1" in control
        assert "libayatana-appindicator-gtk3" in spec
        assert "libc6 (>= 2.36)" in control and "glibc >= 2.36" in spec
        assert "libnotify-bin, xdg-desktop-portal" in control
        assert "libnotify, xdg-desktop-portal" in spec
        assert "xdotool" not in control + spec
        assert "%license /usr/share/licenses/firecrab-desktop\n" in spec
        assert all(f"Version: {build.version()}\n" in s for s in (control, spec))
        root = stage / "root"
        expected = {f"usr/bin/{name}" for name in PROGRAMS}
        expected.update(f"usr/share/licenses/firecrab-desktop/{name}" for name in NOTICES)
        copyright_file = "usr/share/doc/firecrab-desktop/copyright"
        expected.add(copyright_file)
        assert (root / copyright_file).read_bytes().count(b"test") == len(NOTICES)
        expected.add("usr/share/applications/firecrab-desktop.desktop")
        expected.add("usr/share/icons/hicolor/256x256/apps/firecrab-desktop.png")
        actual = {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()}
        assert actual == expected, actual ^ expected
        for path in actual:
            assert (root / path).stat().st_size
            if path != copyright_file:
                assert "/" + path in spec or path.startswith("usr/share/licenses/firecrab-desktop/")
        for exe in PROGRAMS:
            assert os.access(root / "usr/bin" / exe, os.X_OK)
        print(cpu, *sorted(actual), sep="\n  ")


def windows(folder):
    names = {name + ".exe" for name in PROGRAMS}
    fixture(folder / "release", names)
    fixture(folder / "notices", NOTICES)
    tree = ET.parse(HERE / "desktop.wxs")
    assert tree.find(".//{*}MajorUpgrade").get("AllowSameVersionUpgrades") == "yes"
    menu = tree.find(".//{*}StandardDirectory[@Id='ProgramMenuFolder']/{*}Directory/{*}Component")
    shortcut = menu.find("{*}Shortcut")
    assert shortcut.get("Target") == "[#Window]" and shortcut.get("Advertise") != "yes"
    prop = shortcut.find("{*}ShortcutProperty[@Key='System.AppUserModel.ID']")
    assert prop.get("Value") == "SteelCrab.Firecrab"
    remove = menu.find("{*}RemoveRegistryKey[@Root='HKCU']")
    assert remove.get("Action") == "removeOnUninstall"
    assert remove.get("Key") == r"Software\Classes\AppUserModelId\SteelCrab.Firecrab"
    assert menu.find("{*}RemoveFolder").get("On") == "uninstall"
    assert menu.find("{*}RegistryValue[@Root='HKCU']").get("KeyPath") == "yes"
    components = {c.get("Id") for c in tree.findall(".//{*}Component")}
    assert components == {c.get("Id") for c in tree.findall(".//{*}ComponentRef")}
    paths = set()
    for item in tree.findall(".//{*}File"):
        source = item.get("Source").replace("\\", "/")
        if source == "$(var.Icon)":
            assert item.get("Name") == "Firecrab.ico" and (HERE.parent / "assets/icon.ico").is_file()
            continue
        sub = source.replace("$(var.Bin)/", "release/").replace("$(var.Notices)/", "notices/")
        assert (folder / sub).read_bytes() == b"test"
        paths.add(sub)
    assert paths == {f"release/{n}" for n in names} | {f"notices/{n}" for n in NOTICES}
    print("Windows MSI inputs", *sorted(paths), sep="\n  ")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        screen_directory(Path(tmp))
        linux(Path(tmp) / "linux")
        windows(Path(tmp) / "windows")
