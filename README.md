# Sunny Mekanism

**Mekanism 10.8.0 (Minecraft 26.3) ported to [Sunrise](https://github.com/sunrise-org/sunrise) as a four-module native Rust mod.**

Ported from [Mekanism](https://github.com/mekanism/Mekanism) (MIT License, Copyright (c) 2017–2025 Aidan C. Brady).

---

## Modules

| Mod ID | Crate | Scope |
|---|---|---|
| `mekanism` | [`crates/mekanism`](crates/mekanism) | Core machines, all 36 tiered factories, chemicals, radiation, transmitters & logistical sorter, QIO, Digital Miner, Formulaic Assemblicator, Robit, MekaSuit & Meka-Tool, lasers, teleporters, and all 5 core multiblocks (Dynamic Tank, Induction Matrix, Thermoelectric Boiler, Thermal Evaporation Plant, SPS) |
| `mekanismgenerators` | [`crates/mekanism-generators-mod`](crates/mekanism-generators-mod) | Bio, Gas-Burning, Heat, Solar, Advanced Solar, and Wind Generators; Industrial Turbine, Fission Reactor, and Fusion Reactor multiblocks; MekaSuit solar & geothermal units |
| `mekanismtools` | [`crates/mekanism-tools-mod`](crates/mekanism-tools-mod) | Vanilla + Mekanism material paxels, shields, tools, and armour sets (Bronze, Lapis Lazuli, Osmium, Refined Glowstone, Refined Obsidian, Steel) |
| `mekanismadditions` | [`crates/mekanism-additions-mod`](crates/mekanism-additions-mod) | Balloons, plastic & glow blocks, obsidian TNT, walkie-talkie, and baby mobs |

Across all four modules combined: **499** blocks, **287** standalone items, **476** block items, **178** block entity types, **11** entities, **120/120** shipped menus with registered client screens, **27** machine recipe types, **90** data components, **60** network payloads, and **48** `/mek` commands.

---

## Radiation commands

Sunrise requires lowercase command words. Use `/mek radiation addentity <magnitude>` for yourself or `/mek radiation addentity <targets> <magnitude>` for selected entities. Use `/mek radiation removeall` to clear radiation sources. Mekanism on Java spells these subcommands `addEntity` and `removeAll`.

Both `/mek radiation add <magnitude>` and `/mek radiation get` default to the command source’s position and dimension. Supply all three coordinates before an explicit dimension, as in `/mek radiation get 48 64 48 minecraft:the_nether`.

---

## Upstream Sunrise Status

This branch targets the [Sunrise development integration](https://github.com/Solenopsisbot/sunrise/commit/dba4067fc1b5eb747883897433668b8b28e8e5dc) for Minecraft 26.3. All four native manifests pin the same build. The source workspace includes the four modules and can run them together. The development archives can link together against a local prebuilt SDK. A launcher release still needs usage metadata and release attestations.

See [the integration notes and remaining gaps](docs/boundaries.md) for the upstream changes and what has been verified in a live game.

---

## Development Setup

### Prerequisites
- Rust toolchain matching Sunrise's pinned version (edition 2024)
- Python 3.12+
- The matching Sunrise development checkout, obtained below
- Optional, for regenerating carried MIT assets/data and cross-checking against Java: a local checkout of [`mekanism/Mekanism`](https://github.com/mekanism/Mekanism) branch `26.3` (`ae01d09a2753`)

### 1. Link Sunrise and enable git hooks

```sh
git config core.hooksPath .githooks
git clone --single-branch --branch mekanism/dec25-integration https://github.com/Solenopsisbot/sunrise.git sunrise
git -C sunrise checkout --detach dba4067fc1b5eb747883897433668b8b28e8e5dc
```

### 2. Run Rust & Python test suites

```sh
# Full Rust workspace tests & clippy
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

# Public tree & offline Python verification
python3 tools/check_public_tree.py
python3 -m unittest discover -s tools -p 'test_*.py'
python3 -m unittest discover -s crates/mekanism/tests/pa -p 'test_*.py'
```

### 3. Carry over Mekanism MIT assets & data

Carried JSON/PNG/OGG resources from upstream Mekanism (MIT) are regenerated rather than committed to Git (see [docs/carry-over.md](docs/carry-over.md)):

```sh
# Generate the item inventory for the four modules before carrying resources.
mkdir -p target
P10_INVENTORY="$PWD/target/registry-inventory.json" cargo test --locked -p mekanism --test registry_inventory
# Point MEKANISM_SRC at a checkout of mekanism/Mekanism (26.3)
MEKANISM_SRC=/path/to/Mekanism python3 tools/carry_over.py --prepared /path/to/sunrise/.local/sunrise-client/26.3
```

### 4. Package `.smod` archives

Build deterministic `.smod` archives for all four modules (rewriting local crate closures for Sunrise's native SDK and validating manifests, icons, and resource namespaces):

```sh
# Package all four modules into target/smod/
python3 tools/package_smod.py --sdk-modules --carried mods --out target/smod

# Verify deterministic packaging, Cargo closures, and namespace rules
python3 -m unittest -v tools/test_package_smod.py
```

Use `--sdk-modules` for a joint build. Core owns the shared helper modules and each addon declares an exact dependency on that core version. Without this flag, the archives preserve separate helper crates for source inspection. Their local package names overlap in the SDK workspace.

To test the local archives with a prebuilt SDK, select the Rust toolchain used by the SDK and use the matching Sunrise mod tool. Only run this on archives you trust. The command compiles native code and its registry dependencies.

```sh
python3 tools/check_sdk.py --trust-native-code --archives target/smod \
  --prebuilt /path/to/prebuilt --tool /path/to/cargo-sunrise-mod
```

The command checks the module IDs and build pins, then runs Sunrise's `native-layout` and `native-build` commands. Each run writes its own directory under `target/sdk-check`. The final event in `native-build.jsonl` lists the linked libraries and load order.

Signed release `.smod` packages published with GitHub Actions attestations (`.sigstore.json`) can additionally be verified with `cargo sunrise-mod check <file.smod>`.

### 5. Run live in Sunrise (`tools/devrun`)

`tools/devrun/` links the four modules directly into a headless or desktop Sunrise binary for fast iteration without waiting on an SDK archive:

```sh
MODS=all CARRIED=mods RESOURCES=/path/to/sunrise/.local/sunrise-client/26.3 tools/devrun/run.sh
```

### 6. Run the player acceptance suite

Use a separate target executable for the observer. The build below writes `target/fast/devrun`, replacing any development binary at that path. Run from the repository root after carrying resources.

```sh
pa=crates/mekanism/tests/pa
bash "$pa/build-runner.sh" --all
cargo build --manifest-path sunrise/Cargo.toml --locked -p sunrise-client-lib --bin sunrise-ctl --target-dir target
python3 "$pa/batch.py" target/fast/devrun target/debug/sunrise-ctl /path/to/prepared/26.3 \
  --carried mods --output target/pa-run --resume
python3 "$pa/suite.py" --evidence target/pa-run/evidence.json --markdown target/machine-matrix.md
```

Append `--cases multiplayer-windows e16-qio_dashboard` to the batch command for a focused run. `--resume` retries failed or interrupted cases and skips matching successes. Use a new output folder after changing inputs. Check the per-case logs and `artifacts/` for failures. The matrix covers machine variants. The full set of results lives in `evidence.json`.

---

## Documentation

- [CONTRIBUTING.md](CONTRIBUTING.md) — contribution workflow, DCO sign-off, licensing, and agent disclosure rules
- [AGENTS.md](AGENTS.md) — codebase map, invariants, and workflow rules for AI coding agents
- [docs/boundaries.md](docs/boundaries.md) — live PA verification results and upstream Sunrise boundary register (`B1–B14`)
- [docs/carry-over.md](docs/carry-over.md) — how MIT assets/data are carried from upstream Mekanism
- [docs/mekanism-map.md](docs/mekanism-map.md) — Mekanism 26.3 architecture map
- [docs/networks.md](docs/networks.md) — transmitter & multiblock network design
- [docs/recipes.md](docs/recipes.md) — recipe system and lookup design

---

## License & Attribution

Licensed under the [MIT License](LICENSE).

Sunny Mekanism is a Rust port of [Mekanism](https://github.com/mekanism/Mekanism) (MIT License, Copyright (c) 2017–2025 Aidan C. Brady). No Mojang / Minecraft game files, assets, or decompiled vanilla source are included in this repository.
