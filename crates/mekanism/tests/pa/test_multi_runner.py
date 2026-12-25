"""Exercise generated Rust dispatch without building Sunrise or loading game data."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import runner_source as runner


HOST = """
mod mod_api {
    pub mod __private { pub mod native {
        pub struct BuiltMod {
            pub id: &'static str, pub version: &'static str, pub side: super::super::Side,
        }
    }}
    pub enum Side { Both }
    pub struct ModEntry(pub &'static str, pub &'static str);
    impl ModEntry {
        pub fn new(id: &'static str, hook: &'static str) -> Self { Self(id, hook) }
    }
}
mod sunrise_client { pub mod entry { pub fn prepare() { println!("prepare"); } } }
mod sunrise_mod_package { pub mod holder { pub const CAPABILITY: () = (); } }
mod sunrise_mod_host {
    use super::*;
    pub fn main_with(entries: Vec<ModEntry>, built: &'static [BuiltMod], _: &[()], _: ()) {
        assert_eq!(entries.len(), built.len());
        for (entry, descriptor) in entries.iter().zip(built) {
            assert_eq!(entry.0, descriptor.id);
            let Side::Both = descriptor.side;
            println!("{} {} {}", entry.0, descriptor.version, entry.1);
        }
    }
}
"""


@unittest.skipUnless(shutil.which("rustc"), "dispatch probe needs rustc")
class MultiRunner(unittest.TestCase):
    def test_linked_cases(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cases = runner.discover()
            observers = {}
            for _, path in cases.values():
                if path not in observers:
                    stub = root / f"fixture{len(observers)}.rs"
                    # Linking the same observer twice would export the same symbol.
                    stub.write_text(f'#[unsafe(no_mangle)] pub fn {stub.stem}() {{}}\n'
                                    f'pub fn hooks() -> &\'static str {{ "{stub.stem}" }}\n')
                    observers[path] = stub
            fixtures = {name: (case, observers[path]) for name, (case, path) in cases.items()}
            versions = {mod: tomllib.loads(runner.manifest(mod).read_text())["version"]
                        for mod in runner.MODS}
            for selection in (None, "n62", "chamber"):
                dest = root / (selection or "all")
                with patch.object(runner, "discover", return_value=fixtures):
                    runner.stage_runner(dest, selection)
                deps = tomllib.loads((dest / "Cargo.toml").read_text())["dependencies"]
                source = dest / "src/main.rs"
                with source.open("a") as out:
                    out.write(HOST)
                    for mod, (crate, _) in runner.MODS.items():
                        if crate in deps:
                            module = crate.replace("-", "_")
                            out.write(f'#[allow(dead_code)] mod {module} {{ pub fn hooks() -> &\'static str '
                                      f'{{ "{mod}" }} }}\n')
                binary = dest / "probe"
                subprocess.run(["rustc", "--edition=2024", source, "-o", binary], check=True)
                for name in [*fixtures, "unknown", "", None]:
                    with self.subTest(selection=selection, case=name):
                        env = os.environ.copy()
                        env.pop("PA_CASE", None)
                        if name is not None:
                            env["PA_CASE"] = name
                        result = subprocess.run([binary], env=env, capture_output=True, text=True)
                        if name not in fixtures or selection not in (None, name):
                            self.assertNotEqual(result.returncode, 0)
                            self.assertEqual(result.stdout, "")
                            continue
                        case, observer = fixtures[name]
                        expected = ["prepare"]
                        if name == "n62":
                            expected.append(f"mekanism {versions['mekanism']} {observer.stem}")
                        else:
                            expected.extend(f"{mod} {versions[mod]} {mod}" for mod in case.mods)
                            expected.append(f"pa_observer 1.0.0 {observer.stem}")
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertEqual(result.stdout.splitlines(), expected)
