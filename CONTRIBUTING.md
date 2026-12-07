# Contributing to Sunny Mekanism

Thanks for helping bring Mekanism 10.8.0 to Sunrise!

---

## License & DCO

This repository is licensed under the [MIT License](LICENSE), preserving Mekanism's original MIT copyright notice (`Copyright (c) 2017-2025 Aidan C. Brady`).

Every contribution enters under the same MIT license and requires a **Developer Certificate of Origin (DCO)** sign-off (`git commit -s`) certifying that you wrote the contribution or have the right to submit it under MIT:

```sh
git commit -s -m "fix(miner): restore upgrade slots on reload"
```

Every commit must carry a `Signed-off-by:` trailer matching the commit author. To retroactively sign off a branch:

```sh
git rebase --signoff origin/main
```

Commits must **not** include `Co-Authored-By:` or "Generated with" trailers.

---

## Non-Negotiable Rules

1. **Never commit Mojang files or carried asset dumps.**
   - Never commit Minecraft jars, `.local/`, prepared vanilla resources, decompiled vanilla source, or generated `mods/` carry-over outputs.
   - Enable the repo hook once after cloning: `git config core.hooksPath .githooks` (runs `python3 tools/check_public_tree.py`).
2. **Mekanism 26.3 (MIT) is the specification.**
   - Port behaviour faithfully from [Mekanism](https://github.com/mekanism/Mekanism) branch `26.3` (MIT). Cite the Java class and line range in doc comments where helpful (`TileEntityDigitalMiner.java:218-237`).
   - Do not add tolerance hacks, silent fallbacks, or compensating patches to pass a test. If an upstream Sunrise mod API capability is missing, document the boundary cleanly in [docs/boundaries.md](docs/boundaries.md) and refuse safely rather than faking behaviour.
3. **No hardcoded user-facing strings.**
   - Use Mekanism translation keys (`Text::translate`) rather than raw English strings in player-visible UI, chat, or tooltips.
4. **Mod API hygiene.**
   - Depend only on `sunrise-mod-api` (never on Sunrise game internals such as `sunrise-client` or `sunrise-gameplay`).
   - Keep `mekanismgenerators`, `mekanismtools`, and `mekanismadditions` strictly isolated: loading core `mekanism` alone must not register addon blocks, items, entities, menus, commands, or configs.
   - Keep hot paths (`block_entity_tick`, per-entity hooks, transmitter ticks) free of unnecessary heap allocations and string formatting.
5. **One concern per PR.**
   - Keep pull requests focused and reviewable, with targeted tests for every behavioural change.

---

## AI Agent Contributions

AI-assisted contributions are welcome when transparently marked and thoroughly verified:

- Start a PR description with `> 🤖 Opened by <login>'s AI agent` followed by a blank line.
- Start issue descriptions with `> 🤖 Filed by <login>'s AI agent`, reviews with `> 🤖 Review by <login>'s AI agent`, and PR/issue comments with `🤖 Agent:`.
- Do not add `Co-Authored-By:` or "Generated with" lines to commits or PR bodies.
- Report only checks and live runs that were actually executed; never fabricate test results or screenshots.

See [AGENTS.md](AGENTS.md) for the agent-oriented codebase map and workflow checklist.

---

## Running Checks Before Opening a PR

```sh
# 1. Public-tree & formatting checks
python3 tools/check_public_tree.py
cargo fmt --all -- --check

# 2. Rust workspace tests & clippy
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

# 3. Offline Python checks (tools + PA harness tests)
python3 -m unittest discover -s tools -p 'test_*.py'
python3 -m unittest discover -s crates/mekanism/tests/pa -p 'test_*.py'
for f in crates/mekanism/tests/pa/cases/*/test_*.py; do
  python3 -m unittest discover -s "$(dirname "$f")" -p "$(basename "$f")"
done

# 4. Packaging check (when touching manifests, Cargo.toml, or carry_over.py)
python3 tools/package_smod.py --out target/smod --no-carried
```

If your change affects live gameplay behaviour, also run the relevant live PA case(s) with `crates/mekanism/tests/pa/run.py` against a headless Sunrise build (always isolating game data in `mktemp -d` with `SUNRISE_NO_AUDIO=1`) and report the result in your PR description.
