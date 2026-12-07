# Sunny Mekanism: A Map for Agents

Mekanism 10.8.0 (Minecraft 26.3) ported to [Sunrise](https://github.com/sunrise-org/sunrise) as four native Rust mods (`mekanism`, `mekanismgenerators`, `mekanismtools`, `mekanismadditions`). Upstream [Mekanism](https://github.com/mekanism/Mekanism) (MIT, branch `26.3`, commit `ae01d09a2753`) is the behavioural specification wherever Sunrise's mod API supports the feature. Read [CONTRIBUTING.md](CONTRIBUTING.md) once; this file tells you where things live and what bites.

---

## Rules That Bite

- **Never commit Mojang files, carried `mods/` dumps, or secrets.**
  `tools/check_public_tree.py` rejects `.local/`, jars, carried asset outputs, symlinks, and token patterns; run `git config core.hooksPath .githooks` once per clone.
- **Keep live runs away from real player data.**
  Any Sunrise process you launch must use fresh `mktemp -d` folders in `SUNRISE_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, and `--game-dir`, plus `SUNRISE_NO_AUDIO=1`. Never write to `~/.local/share/sunrise*` or `~/.local/bin`.
- **Sign off every commit (`git commit -s`) and mark agent posts.**
  Every commit needs a `Signed-off-by:` trailer and **no** `Co-Authored-By:` / "Generated with" line. Start PR bodies with `> 🤖 Opened by <login>'s AI agent` + blank line, and every comment with `🤖 Agent:`.
- **Stay inside `sunrise-mod-api`.**
  Mod crates never depend on Sunrise game internals (`sunrise-client`, `sunrise-gameplay`, etc.). Keep `mekanism-test-host` strictly in `[dev-dependencies]`.
- **Respect module isolation and the four-module package contract.**
  `crates/mekanism/tests/package_contract.rs` pins exact registration uniqueness, disjoint additivity across all 5 combinations (core alone, core + each addon, all four), 120/120 menu screen factories, and clean double load → reload → shutdown teardown. Update it whenever you intentionally add/remove registered content.
- **No silent fallbacks or workarounds.**
  If an upstream Sunrise hook or capability is missing, refuse safely and record it in [docs/boundaries.md](docs/boundaries.md) rather than inventing divergent behaviour. Never claim a live PA case passed unless it actually exited `0` against a live Sunrise run.
- **Be honest about Sunrise pins.**
  When testing against an unmerged Sunrise integration branch or local patch, state the exact Sunrise commit and any unmerged PRs explicitly in the PR body or report.
- **Keep hot paths allocation-free.**
  Avoid per-tick heap allocations, string formatting, or full-registry scans inside `block_entity_tick`, transmitter network ticks, and entity/HUD hooks.
- **Preserve Mekanism MIT file headers.**
  New Rust files ported from Mekanism begin with:
  `// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.`

---

## Workspace & Crate Map

The workspace has 56 crates under `crates/`, grouped by layer:

### Top-Level Native Mod Crates (4 `.smod` entry points)

| Mod ID | Crate | Entry Point & Manifest |
|---|---|---|
| `mekanism` | `crates/mekanism` | `src/lib.rs` (`Mekanism` hooks), `sunrise-mod.toml`, `data/mekanism/sunrise/menu/` (104 menus) |
| `mekanismgenerators` | `crates/mekanism-generators-mod` | `src/lib.rs` (`MekanismGenerators` hooks), `sunrise-mod.toml`, `data/mekanismgenerators/sunrise/menu/` (16 menus) |
| `mekanismtools` | `crates/mekanism-tools-mod` | `src/lib.rs` (`MekanismTools` hooks), `sunrise-mod.toml` |
| `mekanismadditions` | `crates/mekanism-additions-mod` | `src/lib.rs` (`Additions` hooks), `sunrise-mod.toml`, `data/mekanismadditions/` |

### Core Library Layers (`crates/mekanism-*`)

| Layer | Crates | Owns |
|---|---|---|
| **Foundation & API** | `mekanism-api`, `mekanism-config`, `mekanism-util`, `mekanism-helpers`, `mekanism-registration` | Core types, chemicals, upgrades, tiers, security traits, config specs, math/formatting |
| **Storage & Capabilities** | `mekanism-capabilities`, `mekanism-components`, `mekanism-containers`, `mekanism-inventory` | Energy/chemical/fluid/heat containers, data component codecs, inventory slots & transactions |
| **Tiles, Blocks & Items** | `mekanism-blocks`, `mekanism-items`, `mekanism-tile`, `mekanism-content`, `mekanism-security`, `mekanism-radiation`, `mekanism-worldgen` | Block types, shapes, bounding blocks, `TileEntityMekanism` components, filters, radiation, ore worldgen & retrogen |
| **Recipes & Networking** | `mekanism-recipes`, `mekanism-recipe-lookup`, `mekanism-recipe-viewer`, `mekanism-network`, `mekanism-menus`, `mekanism-commands` | All 27 recipe types, tag-aware recipe lookup, synced menu scalars/payloads, 60 network packets, `/mek` commands |
| **Machines & Feature Tiles** | `mekanism-machines`, `mekanism-chemical-machines`, `mekanism-factories`, `mekanism-miner`, `mekanism-transfer-machines`, `mekanism-utility-machines`, `mekanism-standalone`, `mekanism-teleport`, `mekanism-qio`, `mekanism-robit` | E1/E2/E3b/E3c/E3d/E4 machines, Digital Miner, Assemblicator, Energy Cubes, Tanks, Security Desk, Modification Station, Teleporter, QIO, Robit |
| **Transmitters & Multiblocks** | `mekanism-transmitters`, `mekanism-transporter`, `mekanism-transmitter-blocks`, `mekanism-multiblock`, `mekanism-multiblocks` | Cables, pipes, tubes, logistical transporters/sorter, Dynamic Tank, Induction Matrix, Boiler, Evaporation, SPS |
| **Gear & Client UI/Render** | `mekanism-gear`, `mekanism-tools-gear`, `mekanism-gui`, `mekanism-render`, `mekanism-screens`, `mekanism-machine-screens`, `mekanism-feature-screens`, `mekanism-client` | MekaSuit, Meka-Tool, modules, HUD layers, standalone models, all 104 core client menu screens |
| **Addon Libraries** | `mekanism-generators`, `mekanism-generators-turbine`, `mekanism-generators-fission`, `mekanism-generators-fusion`, `mekanism-generators-client`, `mekanism-tools`, `mekanism-additions` | Generator tiles, reactors/turbine multiblocks, 16 generator screens, paxels/shields/armour, balloons/babies/walkie-talkie |
| **Dev Test Host** | `mekanism-test-host` | Shared `[dev-dependencies]` harness wrapping `mod_api::testing::FakeHost` for fast unit/integration proofs |

### Tooling & Acceptance Harness (`tools/` and `crates/mekanism/tests/`)

| Path | Role |
|---|---|
| `tools/carry_over.py` (+ `test_carry_over.py`) | Carries MIT assets & data from upstream Mekanism (`MEKANISM_SRC`) into `mods/`, separating `needs_code/` and `outside/` |
| `tools/package_smod.py` (+ `test_package_smod.py`) | Stages and zips all 4 `.smod` archives with rewritten SDK `Cargo.toml` closures, icons, and carried resources |
| `tools/registry_inventory.py` | Compares registered Rust IDs against upstream Mekanism registries |
| `tools/check_public_tree.py` | Pre-commit / CI guard rejecting Mojang files, carried blobs, secrets, and symlinks |
| `tools/devrun/` | Standalone binary linking all 4 modules directly into Sunrise for local playtesting & PA runs |
| `crates/mekanism/tests/package_contract.rs` | Combined 4-module registration, Java-oracle, manifest, 120/120 screen, and lifecycle contract suite |
| `crates/mekanism/tests/pa/` | 136 auto-discovered live PA cases across 25 families (`run.py`, `suite.py`, `cases/*/{case.py,observer.rs,test_*.py}`), including real 2-client LAN multiplayer orchestration |

---

## Common Commands

```sh
# Fast crate-local check while iterating
cargo check -p <crate> --tests

# Full workspace checks (run once before pushing)
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

# Four-module contract suite (set P86_DUMP_SNAPSHOT=1 for full counts)
cargo test --locked -p mekanism --test package_contract

# Offline Python checks
python3 tools/check_public_tree.py
python3 -m unittest discover -s tools -p 'test_*.py'
python3 -m unittest discover -s crates/mekanism/tests/pa -p 'test_*.py'
for f in crates/mekanism/tests/pa/cases/*/test_*.py; do
  python3 -m unittest discover -s "$(dirname "$f")" -p "$(basename "$f")"
done

# Carry over MIT assets/data (requires MEKANISM_SRC)
MEKANISM_SRC=/path/to/Mekanism python3 tools/carry_over.py

# Package .smod archives & verify with Sunrise's cargo-sunrise-mod
python3 tools/package_smod.py --carried mods --out target/smod
cargo sunrise-mod check target/smod/mekanism.smod

# Run a single live headless PA case (requires built devrun, sunrise-ctl, prepared resources)
SUNRISE_NO_AUDIO=1 python3 -B crates/mekanism/tests/pa/run.py \
  --case <case-name> --carried mods --artifacts target/pa-artifacts \
  <devrun-bin> <sunrise-ctl-bin> <prepared-26.3-dir>
```

---

## Write Tests With Signal

- Test observable mod behaviour against Mekanism 26.3 rules (slots, energy/chemical/fluid math, transaction abort rollback, NBT persistence, network payloads, security checks), not comments or source strings.
- Prefer fast `mekanism-test-host` unit/integration tests for logic and state machines, and live PA observers (`crates/mekanism/tests/pa/cases/*/observer.rs`) for real Sunrise menu/tick/save/reopen/LAN behaviour.
- When editing an existing PA case, run both its offline `test_*.py` suite and (when Sunrise is available) its live `run.py --case ...` round-trip.
