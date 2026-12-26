"""Discover PA cases and link their observer alongside the installed mods."""
import argparse
from collections.abc import Callable
from dataclasses import dataclass
import json
from pathlib import Path
import re
import runpy
import shutil
import tomllib

from region import handler, upgrade

FIXTURE = Path(__file__).resolve().parent
ROOT = FIXTURE.parents[3]
# Crate directory and carry_over.py output directory, by upstream mod id.
MODS = {"mekanism": ("mekanism", "mekanism")}
for addon in ("generators", "tools", "additions"):
    MODS["mekanism" + addon] = (f"mekanism-{addon}-mod", "mekanism_" + addon)


@dataclass(frozen=True)
class Case:
    block: str
    handlers: tuple
    upgrades: tuple
    # Optional additional player actions after the shared machine open.
    after_open: Callable | None = None
    ticks: int = 100
    mods: tuple = tuple(MODS)
    menu: str | None = None


@dataclass(frozen=True)
class Scenario:
    """A non-menu case supplies its own player actions and inter-process save assertion."""
    drive: Callable
    inspect_save: Callable
    ticks: int = 100
    mods: tuple = tuple(MODS)
    guests: tuple[str, ...] = ()

    def __post_init__(self):
        if not isinstance(self.guests, tuple):
            raise TypeError(
                f"Scenario.guests must be a tuple of player names, got {type(self.guests).__name__}"
            )
        seen = set()
        for guest in self.guests:
            if not isinstance(guest, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,16}", guest):
                raise ValueError(f"invalid guest player name: {guest!r}")
            if guest in seen:
                raise ValueError(f"duplicate guest player name: {guest!r}")
            seen.add(guest)


CHAMBER = Case(
    "mekanism:enrichment_chamber",
    tuple(handler(i, "minecraft:stone", n) for i, n in enumerate((1, 2, 2))),
    tuple(upgrade(i, "minecraft:iron_ingot", n) for i, n in enumerate((2, 3))),
)


def discover(directory=FIXTURE):
    cases = {name: (CHAMBER, directory / "fixture.rs") for name in ("n62", "chamber")}
    for declaration in sorted(directory.glob("cases/*/case.py")):
        for name, case in runpy.run_path(str(declaration))["CASES"].items():
            if name in cases or not re.fullmatch(r"[a-z][a-z0-9_-]*", name):
                raise ValueError(f"duplicate or invalid case {name!r} in {declaration}")
            observer = declaration.with_name("observer.rs")
            if not observer.is_file():
                raise FileNotFoundError(observer)
            cases[name] = (case, observer)
    return cases


def installed(case, name):
    ids = ("mekanism",) if name == "n62" else case.mods
    if not ids or ids[0] != "mekanism" or len(set(ids)) != len(ids):
        raise ValueError(f"invalid mod set for {name}: {ids!r}")
    return {mod: MODS[mod] for mod in ids}


def manifest(mod):
    return ROOT / "crates" / MODS[mod][0] / "sunrise-mod.toml"


def stage_runner(destination, name):
    cases = discover()
    if name is not None:
        cases = {name: cases[name]}
    observers = {}
    groups = {}
    mods = {}
    for key, (case, path) in cases.items():
        selected = installed(case, key)
        mods.update(selected)
        module = observers.setdefault(path, f"observer_{len(observers)}" if name is None else "observer")
        groups.setdefault((module, tuple(selected), key == "n62"), []).append(key)
    template = ROOT / "tools/devrun"
    src = destination / "src"
    src.mkdir(parents=True)
    cargo = (template / "Cargo.toml").read_text()
    for directory in ("sunrise", "crates"):
        cargo = cargo.replace(f"../../{directory}/", f"{ROOT}/{directory}/")
    crates = ["mekanism-api"] + [crate for crate, _ in mods.values() if crate != "mekanism"]
    if FIXTURE / "cases/worldgen/observer.rs" in observers:
        crates.extend(("mekanism-config", "mekanism-worldgen"))
    if FIXTURE / "cases/multiplayer/observer.rs" in observers:
        crates.extend(("mekanism-components", "mekanism-network", "mekanism-qio", "mekanism-security"))
    deps = [f'{crate} = {{ path = "{ROOT}/crates/{crate}" }}' for crate in crates]
    cargo = cargo.replace("[dependencies]", "[dependencies]\n" + "\n".join(deps))
    (destination / "Cargo.toml").write_text(cargo)
    lock = ROOT / "sunrise/Cargo.lock"
    if not lock.is_file():
        lock = ROOT / "Cargo.lock"
    shutil.copy2(lock, destination)

    declarations = "\n".join(
        f'#[path = {json.dumps(str(path))}]\nmod {module};'
        for path, module in observers.items()
    )
    versions = {mod: tomllib.loads(manifest(mod).read_text())["version"] for mod in mods}
    versions["pa_observer"] = "1.0.0"
    arms = []
    for (observer, ids, fixture), names in groups.items():
        hooks = {mod: mods[mod][0].replace("-", "_") for mod in ids}
        # n62 substitutes the fixture for core. Other cases add a separate observer.
        hooks["mekanism" if fixture else "pa_observer"] = observer
        entries = ", ".join(f'ModEntry::new("{mod}", {module}::hooks())'
                            for mod, module in hooks.items())
        records = ", ".join(
            f'BuiltMod {{ id: "{mod}", version: "{versions[mod]}", side: Side::Both }}'
            for mod in hooks
        )
        pattern = " | ".join(f'Ok("{key}")' for key in names)
        arms.append(f'        {pattern} => (|| vec![{entries}], &[{records}]),')
    dispatch = "\n".join(arms)
    (src / "main.rs").write_text(f'''use mod_api::__private::native::BuiltMod;
use mod_api::{{ModEntry, Side}};
{declarations}

fn main() {{
    let (register, built): (fn() -> Vec<ModEntry>, &'static [BuiltMod]) = match std::env::var("PA_CASE").as_deref() {{
{dispatch}
        other => panic!("wrong PA binary or invalid PA_CASE: {{other:?}}"),
    }};
    let startup = sunrise_client::entry::prepare();
    std::hint::black_box(&sunrise_mod_package::holder::CAPABILITY);
    sunrise_mod_host::main_with(register(), built, &[], startup);
}}
''')


def stage_packages(destination, carried, name, case):
    mods = installed(case, name)
    for mod, (crate, carry_dir) in mods.items():
        package = destination / mod
        package.mkdir(parents=True)
        source = ROOT / "crates" / crate
        for file in ("sunrise-mod.toml", "Cargo.toml"):
            shutil.copy2(source / file, package)
        shutil.copytree(source / "src", package / "src")
        assets = carried / carry_dir / "assets"
        if name == "n62":
            for folder in ("particles", "textures/particle", "textures/gui"):
                shutil.copytree(assets / mod / folder, package / "assets" / mod / folder)
            menus = package / "data/mekanism/sunrise/menu"
            menus.mkdir(parents=True)
            shutil.copy2(FIXTURE / "enrichment_chamber.json", menus)
        else:
            for folder in ("assets", "data"):
                shutil.copytree(carried / carry_dir / folder, package / folder)
                if (source / folder).is_dir():
                    shutil.copytree(source / folder, package / folder, dirs_exist_ok=True)
    if name != "n62":
        observer = destination / "pa_observer"
        (observer / "src").mkdir(parents=True)
        (observer / "src/lib.rs").write_text("// The selected observer is linked into devrun.\n")
        (observer / "Cargo.toml").write_text('[package]\nname="pa_observer"\nversion="1.0.0"\n')
        native = tomllib.loads(manifest("mekanism").read_text())["native"]
        deps = "\n".join(f'{mod}="*"' for mod in mods)
        (observer / "sunrise-mod.toml").write_text(
            'id="pa_observer"\nname="PA observer"\nversion="1.0.0"\nside="both"\n'
            f'[dependencies]\n{deps}\n[native]\ngame="{native["game"]}"\nsunrise="{native["sunrise"]}"\n')
    if name != "n62" and isinstance(case, Case):
        namespace, menu = (case.menu or case.block).split(":")
        shipped = manifest(namespace).parent / "data" / namespace / "sunrise/menu" / (menu + ".json")
        staged = destination / namespace / shipped.relative_to(manifest(namespace).parent)
        if shipped.read_bytes() != staged.read_bytes():
            raise AssertionError(f"staged menu differs from {shipped}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--case", default="n62", choices=discover())
    selection.add_argument("--all", action="store_true", help="select any discovered case at startup")
    args = parser.parse_args()
    stage_runner(args.destination, None if args.all else args.case)
