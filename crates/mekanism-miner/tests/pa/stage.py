"""Stage the standalone game fixture with the shared P-A devrun entry."""
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "crates/mekanism/tests/pa"))
from runner_source import stage_runner


def stage(destination):
    stage_runner(destination)
    shutil.copy2(HERE / "fixture.rs", destination / "src/fixture.rs")
    manifest = destination / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace(
        "[dependencies]", f'[dependencies]\nmekanism-tile = {{ path = "{ROOT}/crates/mekanism-tile" }}'
    ))


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
