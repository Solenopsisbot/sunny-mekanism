#!/usr/bin/env bash
# Use --all for runtime PA_CASE selection, --case NAME for one case, or no args for n62.
set -eu
root=$(pwd -P)
build=$(mktemp -d)
trap 'rm -rf "$build"' EXIT
python3 crates/mekanism/tests/pa/runner_source.py "$build" "$@"
CARGO_TARGET_DIR="$root/target" cargo build --manifest-path "$build/Cargo.toml" --profile fast --config profile.fast.opt-level=1 --config profile.fast.debug=0 --config profile.fast.strip=true
# What this branch's four production modules declare, for tools/carry_over.py: a recipe whose
# ingredient or result item is not declared here is held back in needs_code/ instead of being
# packaged and stopping the game's recipe load.
P10_INVENTORY="$root/target/registry-inventory.json" CARGO_TARGET_DIR="$root/target" \
    cargo test -p mekanism --test registry_inventory
