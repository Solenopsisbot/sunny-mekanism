"""Unit tests for `tools/package_smod.py` covering all four Sunny Mekanism modules."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest
import zipfile

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import check_sdk  # noqa: E402
import package_smod  # noqa: E402


class PackageSmodTests(unittest.TestCase):
    def test_packages_all_four_modules_deterministically_with_valid_cargo_closures(self):
        with tempfile.TemporaryDirectory() as tmp:
            out1 = Path(tmp) / "run1"
            out2 = Path(tmp) / "run2"

            expected_addons = {
                "mekanismgenerators": "^10.8",
                "mekanismtools": "=10.8.0",
                "mekanismadditions": "=10.8.0",
            }

            for mod_id, spec in package_smod.MODULES.items():
                r1 = package_smod.package_module(
                    package_smod.REPO,
                    spec,
                    carried_root=None,
                    out_dir=out1,
                )
                r2 = package_smod.package_module(
                    package_smod.REPO,
                    spec,
                    carried_root=None,
                    out_dir=out2,
                )
                self.assertEqual(r1["sha256"], r2["sha256"], f"{mod_id}: non-deterministic zip")
                self.assertEqual(r1["size"], r2["size"])

                smod_path = out1 / f"{mod_id}.smod"
                self.assertTrue(smod_path.is_file())
                with zipfile.ZipFile(smod_path, "r") as zf:
                    names = zf.namelist()
                    self.assertEqual(names, sorted(names), f"{mod_id}: zip entries must be sorted")
                    self.assertIn("sunrise-mod.toml", names)
                    self.assertIn("Cargo.toml", names)
                    lock = zf.read("Cargo.lock")
                    self.assertEqual(lock, (package_smod.REPO / "Cargo.lock").read_bytes())
                    pins = {
                        pkg["name"] for pkg in tomllib.loads(lock.decode())["package"]
                        if pkg.get("source") == "registry+https://github.com/rust-lang/crates.io-index"
                        and pkg.get("checksum")
                    }
                    self.assertIn("src/lib.rs", names)
                    self.assertIn("icon.png", names)
                    self.assertIn("LICENSE", names)
                    self.assertNotIn("page.toml", names)
                    self.assertFalse(any(n.startswith("page/") for n in names))
                    self.assertFalse(any("PORTING.md" in n for n in names))
                    self.assertFalse(
                        any(
                            n.startswith("tests/")
                            or (len(n.split("/")) >= 3 and n.split("/")[0] == "crates" and n.split("/")[2] == "tests")
                            for n in names
                        )
                    )

                    if mod_id == "mekanismtools":
                        # Geometry baking resolves shield materials in the item atlas.
                        atlas = json.loads(zf.read("assets/minecraft/atlases/items.json"))
                        for material in ("mekanismtools:entity/shield/bronze",
                                         "minecraft:entity/shield/creeper"):
                            namespace, path = material.split(":")
                            sprites = {
                                f"{namespace}:{source['prefix']}{path.removeprefix(source['source'] + '/')}"
                                for source in atlas["sources"]
                                if source["type"].split(":")[-1] == "directory"
                                and path.startswith(source["source"] + "/")
                            }
                            self.assertIn(material, sprites)

                    # Validate sunrise-mod.toml
                    manifest = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
                    self.assertEqual(manifest["id"], mod_id)
                    self.assertEqual(manifest["api"], "0.2")
                    self.assertEqual(manifest["capabilities"], ["registries"])
                    self.assertEqual(manifest["side"], "both")
                    self.assertEqual(manifest["native"]["game"], "26.3")
                    self.assertEqual(len(manifest["native"]["sunrise"]), 40)

                    # Validate every Cargo.toml inside the .smod closure
                    cargo_files = [n for n in names if n == "Cargo.toml" or n.endswith("/Cargo.toml")]
                    self.assertEqual(len(cargo_files), r1["crates"])
                    for cargo_rel in cargo_files:
                        cargo = tomllib.loads(zf.read(cargo_rel).decode("utf-8"))
                        self.assertNotIn("workspace", cargo, f"{mod_id}:{cargo_rel}")
                        self.assertNotIn("dev-dependencies", cargo, f"{mod_id}:{cargo_rel}")
                        self.assertNotIn("patch", cargo, f"{mod_id}:{cargo_rel}")
                        self.assertNotIn("replace", cargo, f"{mod_id}:{cargo_rel}")
                        self.assertEqual(cargo["package"]["edition"], "2024")
                        self.assertEqual(cargo["package"]["license"], "MIT")

                        for section in ("dependencies", "build-dependencies"):
                            for key, dep in cargo.get(section, {}).items():
                                if isinstance(dep, dict) and "path" in dep:
                                    continue
                                name = dep.get("package", key) if isinstance(dep, dict) else key
                                self.assertIn(name, pins, f"{mod_id}: missing registry pin for {name}")

                        deps = cargo.get("dependencies", {})
                        if "sunrise-mod-api" in deps:
                            self.assertEqual(
                                deps["sunrise-mod-api"]["path"],
                                package_smod.SDK_API_PATH,
                                f"{mod_id}:{cargo_rel}: wrong SDK path",
                            )
                        for dep_name, dep_spec in deps.items():
                            if isinstance(dep_spec, dict) and "path" in dep_spec:
                                p = dep_spec["path"]
                                if dep_name == "sunrise-mod-api":
                                    continue
                                # Resolve path relative to this Cargo.toml and confirm it stays inside the zip
                                base = Path(cargo_rel).parent
                                resolved = (base / p).as_posix()
                                # Normalize '..' segments manually
                                stack: list[str] = []
                                for part in resolved.split("/"):
                                    if part in ("", "."):
                                        continue
                                    if part == "..":
                                        self.assertTrue(stack, f"{mod_id}:{cargo_rel}: {dep_name} escapes root")
                                        stack.pop()
                                    else:
                                        stack.append(part)
                                target_toml = "/".join(stack + ["Cargo.toml"])
                                self.assertIn(
                                    target_toml,
                                    names,
                                    f"{mod_id}:{cargo_rel}: missing local dep {target_toml}",
                                )

                    root_cargo = tomllib.loads(zf.read("Cargo.toml").decode("utf-8"))
                    if mod_id in expected_addons:
                        self.assertEqual(manifest["dependencies"]["mekanism"], expected_addons[mod_id])
                        self.assertNotIn(
                            "mekanism",
                            root_cargo.get("dependencies", {}),
                            f"{mod_id}: addon Cargo.toml must omit mekanism dep to avoid CargoConflict",
                        )
                    else:
                        self.assertNotIn("dependencies", manifest)

    def test_sdk_modules_have_one_owner_and_one_sdk_binding_per_archive(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            owners = {}
            for mod_id, spec in package_smod.MODULES.items():
                report = package_smod.package_module(
                    package_smod.REPO, spec, carried_root=None, out_dir=out,
                    sdk_modules=True, sunrise_commit="a" * 40,
                )
                with zipfile.ZipFile(report["path"]) as archive:
                    names = archive.namelist()
                    self.assertEqual([n for n in names if n.endswith("Cargo.toml")], ["Cargo.toml"])
                    self.assertFalse(any(n.startswith("crates/") for n in names))
                    cargo = tomllib.loads(archive.read("Cargo.toml").decode())
                    manifest = tomllib.loads(archive.read("sunrise-mod.toml").decode())
                    self.assertEqual(manifest["native"]["sunrise"], "a" * 40)
                    self.assertEqual(cargo["package"]["version"], manifest["version"])
                    deps = cargo["dependencies"]
                    self.assertEqual(
                        {k: v["path"] for k, v in deps.items() if isinstance(v, dict) and "path" in v},
                        {"sunrise-mod-api": package_smod.SDK_API_PATH},
                    )
                    if mod_id == "mekanism":
                        self.assertEqual(deps["getrandom"], "0.2")
                        self.assertEqual(deps["toml"], "1")
                        self.assertEqual(deps["serde"]["features"], ["derive"])
                    else:
                        self.assertEqual(manifest["dependencies"], {"mekanism": "=10.8.0"})
                        self.assertNotIn("mekanism", deps)
                    for name in names:
                        if name.startswith("src/mekanism_") and name.count("/") == 2 and name.endswith("/mod.rs"):
                            module = name.split("/")[1]
                            self.assertNotIn(module, owners)
                            owners[module] = mod_id
            with self.assertRaisesRegex(ValueError, "Sunrise build"):
                check_sdk.unpack(out, out / "wrong", "b" * 40)
            check_sdk.unpack(out, out / "mods", "a" * 40)
            self.assertEqual(
                {p.parent.name for p in (out / "mods").glob("*/sunrise-mod.toml")},
                set(package_smod.MODULES),
            )
            self.assertEqual(owners["mekanism_api"], "mekanism")
            self.assertEqual(owners["mekanism_generators"], "mekanismgenerators")
            self.assertEqual(owners["mekanism_tools"], "mekanismtools")
            self.assertEqual(owners["mekanism_additions"], "mekanismadditions")

    def test_sdk_paths_distinguish_local_shared_and_literal_tokens(self):
        from smod_modules import qualify_paths

        unchanged = (
            '// crate::one\n/* outer /* nested */ mekanism_api::X */\n'
            'let a = r##"quote " crate::one"##; let b = "mekanism_api::X";\n'
            "let quote = '\"'; $crate::item();\n"
        )
        self.assertEqual(
            qualify_paths(
                unchanged + "use crate::one; use mekanism_api::X; ::mekanism_tools::item();",
                "mekanism_tools", {"mekanism_api": "mekanism", "mekanism_tools": "crate"},
            ),
            unchanged + "use crate::mekanism_tools::one; use mekanism::mekanism_api::X; "
            "crate::mekanism_tools::item();",
        )

    def test_sunrise_commit_override_and_carried_overlay(self):
        with tempfile.TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            (carried / "mekanism/assets/mekanism/lang").mkdir(parents=True)
            (carried / "mekanism/assets/mekanism/lang/en_us.json").write_text('{"k": "v"}\n')
            (carried / "mekanism/data/c/tags/item").mkdir(parents=True)
            (carried / "mekanism/data/c/tags/item/ingots.json").write_text('{"values": []}\n')

            pin = "a" * 40
            out = Path(tmp) / "out"
            report = package_smod.package_module(
                package_smod.REPO,
                package_smod.MODULES["mekanism"],
                carried_root=carried,
                out_dir=out,
                sunrise_commit=pin,
            )
            self.assertEqual(report["asset_files"], 1)
            self.assertGreater(report["data_files"], 100)  # 104 shipped menus + carried tag
            with zipfile.ZipFile(out / "mekanism.smod", "r") as zf:
                manifest = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
                self.assertEqual(manifest["native"]["sunrise"], pin)
                self.assertIn("assets/mekanism/lang/en_us.json", zf.namelist())
                self.assertIn("data/c/tags/item/ingots.json", zf.namelist())
                self.assertIn("data/mekanism/sunrise/menu/crusher.json", zf.namelist())

    def test_refuses_symlinked_workspace_lock(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            spec = package_smod.MODULES["mekanism"]
            root = repo / "crates" / spec.crate_dir
            root.mkdir(parents=True)
            (root / "sunrise-mod.toml").write_bytes(
                (package_smod.REPO / "crates" / spec.crate_dir / "sunrise-mod.toml").read_bytes()
            )
            (repo / "Cargo.toml").write_text("[workspace]\n")
            (repo / "Cargo.lock").symlink_to(package_smod.REPO / "Cargo.lock")
            with self.assertRaisesRegex(ValueError, "regular workspace lockfile"):
                package_smod.package_module(repo, spec, carried_root=None, out_dir=repo)

    def test_namespace_fence_rejects_foreign_namespace_assets(self):
        with self.assertRaises(ValueError):
            package_smod.check_content_path_and_namespace(
                "assets/minecraft/textures/block/stone.png", "mekanism", ()
            )
        with self.assertRaises(ValueError):
            package_smod.check_content_path_and_namespace(
                "assets/mekanism/lang/ry_UA.json", "mekanism", ()
            )
        # Valid shared paths pass
        package_smod.check_content_path_and_namespace(
            "assets/minecraft/atlases/blocks.json", "mekanism", ()
        )
        package_smod.check_content_path_and_namespace(
            "data/neoforge/data_maps/item/furnace_fuels.json", "mekanism", ()
        )
        package_smod.check_content_path_and_namespace(
            "data/c/tags/item/ingots/osmium.json", "mekanism", ()
        )


if __name__ == "__main__":
    unittest.main()
