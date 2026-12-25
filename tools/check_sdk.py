#!/usr/bin/env python3
"""Build the four local development archives together with a prebuilt Sunrise SDK."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import zipfile

from package_smod import MODULES


def unpack(archives, mods, commit):
    for name in MODULES:
        with zipfile.ZipFile(archives / f"{name}.smod") as archive:
            manifest = tomllib.loads(archive.read("sunrise-mod.toml").decode())
            if manifest["id"] != name or manifest["native"]["sunrise"] != commit:
                raise ValueError(f"{name}: module identity or Sunrise build does not match")
            if "Cargo.lock" not in archive.namelist() or any(
                p.startswith("crates/") for p in archive.namelist()
            ):
                raise ValueError(f"{name}: rebuild with package_smod.py --sdk-modules")
            archive.extractall(mods / name)


def build(tool, sdk, archives, work):
    def request(verb, **fields):
        result = subprocess.run(
            [tool, "sunrise-mod", verb], text=True, stdout=subprocess.PIPE,
            input=json.dumps(dict(contract=2, **fields)) + "\n",
        )
        (work / f"{verb}.jsonl").write_text(result.stdout)
        if result.returncode:
            raise RuntimeError(f"{verb} failed in {work}\n{result.stdout[-3000:]}")
        return json.loads(result.stdout.splitlines()[-1])

    info = json.loads((sdk / "sunrise-prebuilt.json").read_text())
    mods = work / "mods"
    unpack(archives, mods, info["commit"])
    package = request(
        "native-layout", prebuilt=str(sdk), build=info["commit"], host=info["target"],
        target=info["side"], out=str(work / "package"),
    )["package"]
    toolchain = dict(
        dir=subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip(),
        target=info["target"], cargo_home=str(Path(os.environ.get("CARGO_HOME", "~/.cargo"))
                                           .expanduser().resolve()),
    )
    built = request(
        "native-build", work=str(work / "build"), toolchain=toolchain, package=package,
        mods=str(mods), target=info["side"], registry=True,
    )
    if built["event"] != "built" or sorted(built["mods"]) != sorted(MODULES):
        raise RuntimeError(f"expected all Mekanism modules in {work}/native-build.jsonl")
    if not built["libraries"] or not all(Path(p).is_file() for p in built["libraries"]):
        raise RuntimeError(f"missing native libraries in {work}")
    return built


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trust-native-code", action="store_true", required=True,
                        help="allow compiling these local archives and their dependencies")
    parser.add_argument("--tool", type=Path, required=True, help="cargo-sunrise-mod executable")
    parser.add_argument("--prebuilt", type=Path, required=True)
    parser.add_argument("--archives", type=Path, default=Path("target/smod"))
    parser.add_argument("--out", type=Path, default=Path("target/sdk-check"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(dir=args.out, prefix="build-")).resolve()
    print(f"Build logs and outputs in {work}", flush=True)
    built = build(args.tool.resolve(), args.prebuilt.resolve(), args.archives, work)
    print(f"Linked via {built['route']}: {', '.join(built['mods'])}")


if __name__ == "__main__":
    main()
