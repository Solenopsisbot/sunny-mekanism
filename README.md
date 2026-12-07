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

Across all four modules combined: **499** blocks, **287** standalone items, **476** block items, **178** block entity types, **11** entities, **120/120** shipped menus with registered client screens, **27** machine recipe types, **90** data components, **60** network payloads, **48** `/mek` commands, and **3,310** passing Rust unit/integration tests.

---

## Upstream Sunrise Status

This port targets Sunrise's native mod API for Minecraft 26.3. A set of upstream `mod-api/*` pull requests on [`sunrise-org/sunrise`](https://github.com/sunrise-org/sunrise) is currently in review/rollup; once those PRs land on Sunrise `main`, the `[native] sunrise` commit pin in all four `sunrise-mod.toml` manifests will be updated to that Sunrise release commit and published builds will target Sunrise's prebuilt SDK directly.

See [docs/boundaries.md](docs/boundaries.md) for the exact disposition of upstream boundaries (`B1–B14`) and live headless PA verification coverage (**31/31** non-held PA family representatives verified end-to-end, including all 5/5 core multiblocks and 3/3 real two-client LAN multiplayer cases).

---

## Development Setup

### Prerequisites
- Rust toolchain matching Sunrise's pinned version (edition 2024)
- Python 3.12+
- A local checkout of [`sunrise-org/sunrise`](https://github.com/sunrise-org/sunrise) (with the required `mod-api/*` PRs integrated until merged to `main`)
- Optional, for regenerating carried MIT assets/data and cross-checking against Java: a local checkout of [`mekanism/Mekanism`](https://github.com/mekanism/Mekanism) branch `26.3` (`ae01d09a2753`)

### 1. Link Sunrise and enable git hooks

```sh
git config core.hooksPath .githooks
ln -s /path/to/sunrise sunrise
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
# Point MEKANISM_SRC at a checkout of mekanism/Mekanism (26.3)
MEKANISM_SRC=/path/to/Mekanism python3 tools/carry_over.py
```

### 4. Package `.smod` archives

Build deterministic `.smod` archives for all four modules (rewriting local crate closures for Sunrise's native SDK and validating manifests, icons, and resource namespaces):

```sh
# Package all four modules into target/smod/
python3 tools/package_smod.py --carried mods --out target/smod

# Verify deterministic packaging, Cargo closures, and namespace rules
python3 -m unittest -v tools/test_package_smod.py
```

Signed release `.smod` packages published with GitHub Actions attestations (`.sigstore.json`) can additionally be verified with `cargo sunrise-mod check <file.smod>`.

### 5. Run live in Sunrise (`tools/devrun`)

`tools/devrun/` links the four modules directly into a headless or desktop Sunrise binary for fast iteration without waiting on an SDK archive:

```sh
MODS=all CARRIED=mods RESOURCES=/path/to/sunrise/.local/sunrise-client/26.3 tools/devrun/run.sh
```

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
