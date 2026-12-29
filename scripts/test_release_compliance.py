import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_compliance as rc


def package(
    pid,
    name,
    version="1.0.0",
    *,
    license="MIT",
    kinds=None,
    manifest_path=None,
):
    return {
        "id": pid,
        "name": name,
        "version": version,
        "license": license,
        "license_file": None,
        "source": f"registry+https://example/{name}",
        "repository": None,
        "manifest_path": manifest_path or f"/missing/{name}/Cargo.toml",
        "targets": [{"kind": kinds or ["lib"]}],
    }


class ReleaseComplianceTests(unittest.TestCase):
    def cargo_fixture(self, root: Path):
        api_dir = root / "api"
        dep_dir = root / "runtime"
        dev_dir = root / "dev"
        proc_dir = root / "macro"
        for directory in (api_dir, dep_dir, dev_dir, proc_dir):
            directory.mkdir()
            (directory / "Cargo.toml").write_text(
                "[package]\nname='x'\nversion='0.1.0'\n", encoding="utf-8"
            )
        (dep_dir / "LICENSE-MIT").write_text("MIT text\n", encoding="utf-8")
        return {
            "packages": [
                package(
                    "api",
                    "firecrab-api",
                    manifest_path=str(api_dir / "Cargo.toml"),
                ),
                package(
                    "runtime",
                    "runtime-dep",
                    manifest_path=str(dep_dir / "Cargo.toml"),
                ),
                package(
                    "dev",
                    "dev-dep",
                    manifest_path=str(dev_dir / "Cargo.toml"),
                ),
                package(
                    "macro",
                    "macro-dep",
                    kinds=["proc-macro"],
                    manifest_path=str(proc_dir / "Cargo.toml"),
                ),
            ],
            "workspace_members": ["api"],
            "resolve": {
                "nodes": [
                    {
                        "id": "api",
                        "deps": [
                            {
                                "pkg": "runtime",
                                "dep_kinds": [{"kind": None, "target": None}],
                            },
                            {
                                "pkg": "dev",
                                "dep_kinds": [{"kind": "dev", "target": None}],
                            },
                            {
                                "pkg": "macro",
                                "dep_kinds": [{"kind": None, "target": None}],
                            },
                        ],
                    },
                    {"id": "runtime", "deps": []},
                    {"id": "dev", "deps": []},
                    {"id": "macro", "deps": []},
                ]
            },
        }

    def test_cargo_sets_separate_runtime_from_dev_and_proc_macro(self):
        with tempfile.TemporaryDirectory() as tmp:
            runtime, build = rc.cargo_sets(self.cargo_fixture(Path(tmp)))
        self.assertEqual(runtime, {"runtime"})
        self.assertEqual(build, {"dev", "macro"})

    def test_cargo_workspace_runtime_dependencies_are_included(self):
        with tempfile.TemporaryDirectory() as tmp:
            metadata = self.cargo_fixture(Path(tmp))
            for name in ("firecrab-api", "fc-screen", "fc-window", "fc-wire"):
                with self.subTest(name=name):
                    metadata["packages"][0]["name"] = name
                    runtime, build = rc.cargo_sets(metadata)
                    self.assertEqual(runtime, {"runtime"})
                    self.assertEqual(build, {"dev", "macro"})

    def test_vendored_ui_keeps_one_runtime_license(self):
        with tempfile.TemporaryDirectory() as tmp:
            metadata = self.cargo_fixture(Path(tmp))
            metadata["packages"][0]["name"] = "firecrab-desktop"
            metadata["packages"][1].update(name="podbag-ui", source=None, license="Apache-2.0")
            metadata["workspace_members"].append("runtime")
            runtime, build = rc.cargo_sets(metadata)
            records, _ = rc.cargo_records([metadata], runtime, build)
        self.assertEqual([(r["name"], r["license"]) for r in records], [("podbag-ui", "Apache-2.0")])

    def test_headless_ui_adds_its_runtime_dependencies_to_the_host(self):
        with tempfile.TemporaryDirectory() as tmp:
            host = self.cargo_fixture(Path(tmp))
            ui = json.loads(json.dumps(host).replace('"runtime"', '"ui-runtime"'))
            for item in ui["packages"]:
                if item["id"] in ui["workspace_members"]:
                    item["name"] = "firecrab-desktop"
            runtime, build = rc.merge_cargo_sets([host, ui])
            self.assertIn("ui-runtime", runtime)
            self.assertIn("runtime", runtime)
            self.assertNotIn("ui-runtime", build)

    def test_only_the_unmodified_option_ext_crate_gets_the_mpl_exception(self):
        crate = dict(ecosystem="cargo", name="option-ext", version="0.2.0",
                     license="MPL-2.0", source="registry+https://github.com/rust-lang/crates.io-index")
        self.assertFalse(rc.license_allowed("MPL-2.0"))
        self.assertEqual(rc.validate_runtime([crate]), [])
        for change in [
            dict(name="other"), dict(license="GPL-3.0-only"), dict(ecosystem="other"),
            dict(source="git+https://example.org/fork"), dict(version="0.3.0"),
        ]:
            self.assertEqual(len(rc.validate_runtime([{**crate, **change}])), 1)

    def test_license_policy_rejects_gpl_only_but_accepts_dual_and_lgpl(self):
        self.assertFalse(rc.license_allowed("GPL-2.0-only"))
        self.assertFalse(rc.license_allowed("AGPL-3.0-only"))
        self.assertTrue(rc.license_allowed("MIT OR GPL-2.0-only"))
        self.assertTrue(rc.license_allowed("LGPL-2.1-only"))
        self.assertTrue(rc.license_allowed("Apache-2.0"))
        self.assertFalse(rc.license_allowed(None))

    def test_license_policy_fails_closed_on_unreviewed_declarations(self):
        for expression in (
            "Proprietary",
            "GPLv2",
            "LicenseRef-file:COPYING",
            "SEE LICENSE IN LICENSE",
            "Unknown-License-1.0",
        ):
            with self.subTest(expression=expression):
                self.assertFalse(rc.license_allowed(expression))
        self.assertFalse(rc.license_allowed("MIT AND GPL-2.0-only"))
        self.assertTrue(rc.license_allowed("MIT AND BSD-3-Clause"))
        self.assertTrue(rc.license_allowed("MIT/Apache-2.0"))
        self.assertTrue(rc.license_allowed("Apache-2.0/MIT"))
        self.assertTrue(
            rc.license_allowed("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT")
        )

    def test_cargo_records_keep_packaged_license_text(self):
        with tempfile.TemporaryDirectory() as tmp:
            metadata = self.cargo_fixture(Path(tmp))
            runtime, build = rc.cargo_sets(metadata)
            runtime_records, _ = rc.cargo_records([metadata], runtime, build)
        self.assertEqual(runtime_records[0]["name"], "runtime-dep")
        self.assertEqual(runtime_records[0]["notices"][0]["name"], "LICENSE-MIT")
        self.assertIn("MIT text", runtime_records[0]["notices"][0]["text"])

    def test_render_notices_distinguishes_runtime_and_build_only(self):
        runtime = [
            {
                "ecosystem": "cargo",
                "name": "ratatui",
                "version": "19",
                "license": "MIT",
                "source": None,
                "notices": [],
            }
        ]
        build = [
            {
                "ecosystem": "cargo",
                "name": "syn",
                "version": "8",
                "license": "MIT",
                "source": None,
                "notices": [],
            }
        ]
        text = rc.render_notices(runtime, build)
        self.assertIn("Runtime dependencies: 1", text)
        self.assertIn("Build/test-only dependencies: 1", text)
        self.assertIn("cargo :: ratatui 19", text)
        self.assertIn("Build/test-only inventory", text)
        self.assertIn("cargo :: syn 8 :: MIT", text)

    def test_main_writes_inventory_and_fails_on_incompatible_runtime_license(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            metadata = self.cargo_fixture(root)
            for item in metadata["packages"]:
                if item["id"] == "runtime":
                    item["license"] = "GPL-2.0-only"
            cargo = root / "cargo.json"
            cargo.write_text(json.dumps(metadata), encoding="utf-8")
            notices = root / "out" / "THIRD_PARTY_NOTICES.txt"
            inventory = root / "out" / "release-license-inventory.json"
            code = rc.main(
                [
                    "--cargo-metadata",
                    str(cargo),
                    "--notices-out",
                    str(notices),
                    "--inventory-out",
                    str(inventory),
                    "--deny-incompatible",
                ]
            )
            self.assertEqual(code, 1)
            self.assertTrue(notices.is_file())
            data = json.loads(inventory.read_text(encoding="utf-8"))
            self.assertEqual(len(data["runtime"]), 1)

    def test_host_notices_include_the_terminal_art_and_rust_runtime(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            metadata = self.cargo_fixture(root)
            metadata["packages"][0]["name"] = "firecrab-desktop"
            cargo = root / "ui.json"
            cargo.write_text(json.dumps(metadata), encoding="utf-8")
            notices = root / "notices"
            self.assertEqual(rc.main([
                "--cargo-metadata", str(cargo),
                "--notices-out", str(notices),
                "--inventory-out", str(root / "inventory.json"),
            ]), 0)
            text = notices.read_text(encoding="utf-8")
            self.assertIn("Artwork and lettering", text)
            self.assertIn("Rust standard library", text)

    def test_multi_target_union_keeps_target_only_runtime_packages(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def target_metadata(label: str, dep_id: str):
                api_dir = root / f"api-{label}"
                dep_dir = root / dep_id
                api_dir.mkdir()
                dep_dir.mkdir()
                (api_dir / "Cargo.toml").write_text(
                    "[package]\nname='firecrab-api'\nversion='0.1.0'\n",
                    encoding="utf-8",
                )
                (dep_dir / "Cargo.toml").write_text(
                    f"[package]\nname='{dep_id}'\nversion='1.0.0'\n",
                    encoding="utf-8",
                )
                return {
                    "packages": [
                        package(
                            "api",
                            "firecrab-api",
                            manifest_path=str(api_dir / "Cargo.toml"),
                        ),
                        package(
                            dep_id,
                            dep_id,
                            manifest_path=str(dep_dir / "Cargo.toml"),
                        ),
                    ],
                    "workspace_members": ["api"],
                    "resolve": {
                        "nodes": [
                            {
                                "id": "api",
                                "deps": [
                                    {
                                        "pkg": dep_id,
                                        "dep_kinds": [{"kind": None, "target": None}],
                                    }
                                ],
                            },
                            {"id": dep_id, "deps": []},
                        ]
                    },
                }

            x86 = target_metadata("x86", "x86-runtime")
            arm = target_metadata("arm", "arm-runtime")
            runtime, build = rc.merge_cargo_sets([x86, arm])
            runtime_records, build_records = rc.cargo_records(
                [x86, arm], runtime, build
            )

        self.assertEqual(runtime, {"x86-runtime", "arm-runtime"})
        self.assertEqual(build, set())
        self.assertEqual(
            {item["name"] for item in runtime_records},
            {"x86-runtime", "arm-runtime"},
        )
        self.assertEqual(build_records, [])

    def test_every_embedded_guest_program_reaches_the_shipped_notices(self):
        repo = Path(rc.__file__).resolve().parents[1]
        guests = sorted(
            manifest.parent.name
            for manifest in repo.glob("firecrab-desktop/fc-*/Cargo.toml")
            if (manifest.parent / "src/main.rs").is_file()
        )
        self.assertEqual(guests, ["fc-screen", "fc-window"])
        for name in (".github/workflows/release.yml", "scripts/ci-prepare-install-payload.sh"):
            text = (repo / name).read_text(encoding="utf-8")
            with self.subTest(name=name):
                self.assertIn(f"for guest in {' '.join(guests)}; do", text)
                for guest in guests:
                    self.assertIn(
                        f"cargo fetch --locked --manifest-path firecrab-desktop/{guest}/Cargo.toml", text
                    )


if __name__ == "__main__":
    unittest.main()
