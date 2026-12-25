#!/usr/bin/env bash
# Run Mekanism (core alone, core + any addon subset, or all four modules) in a local game,
# through an executable that has the selected crates linked in.
#
#   tools/devrun/run.sh [--world NAME --creative ...]              # core alone (mekanism)
#   MODS=all tools/devrun/run.sh [--world NAME ...]                # all four modules
#   MODS="mekanism mekanismgenerators" tools/devrun/run.sh ...     # core + Generators
#   MODS="mekanism mekanismtools" tools/devrun/run.sh ...          # core + Tools
#   MODS="mekanism mekanismadditions" tools/devrun/run.sh ...      # core + Additions
#
# Builds tools/devrun (the selected mod(s) + one link when the game is already built), stages each
# module's manifest, carried resources, and crate-authored data beside the executable where the
# game reads them (<exe>/sunrise-native-mods/<mod_id>/), and starts the game with fresh homes.
#
# Environment:
#   MODS       space- or comma-separated mod IDs (`mekanism`, `mekanismgenerators`, `mekanismtools`,
#              `mekanismadditions`), or `all` (default: `${MOD:-mekanism}`). `mekanism` is always
#              included first because every addon depends on it.
#   MOD        legacy alias for a single mod selection when MODS is unset (default mekanism)
#   CARRIED    carried resources root produced by tools/carry_over.py (default $ROOT/mods)
#   SLOT       the target directory holding the game build            (default target/devrun-target)
#   RUN        the staged runtime directory                           (default target/devrun)
#   CONFIG     cargo config arguments, e.g. "--config profile.fast.opt-level=1"; must be the same
#              ones the game was built with, or the whole game is rebuilt
#   RESOURCES  the prepared resources folder (default $ROOT/sunrise/.local/sunrise-client/26.3)
#   GAME_DIR   the game folder (default a fresh mktemp -d)
#
# Nothing is written into the checkout or into a real player's folders.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
CARRIED=${CARRIED:-$ROOT/mods}
SLOT=${SLOT:-$ROOT/target/devrun-target}
RUN=${RUN:-$ROOT/target/devrun}
RESOURCES=${RESOURCES:-$ROOT/sunrise/.local/sunrise-client/26.3}
GAME_DIR=${GAME_DIR:-$(mktemp -d)}
: "${SUNRISE_HOME:=$(mktemp -d)}"
: "${SUNRISE_LAUNCHER_HOME:=$(mktemp -d)}"
: "${XDG_DATA_HOME:=$(mktemp -d)}"
: "${XDG_CONFIG_HOME:=$(mktemp -d)}"
export SUNRISE_HOME SUNRISE_LAUNCHER_HOME XDG_DATA_HOME XDG_CONFIG_HOME
export SUNRISE_NO_AUDIO=1 SUNRISE_LAUNCHER_NO_SELF_UPDATE=1

# Parse MODS (falling back to legacy MOD, then core-only `mekanism`).
RAW_MODS=${MODS:-${MOD:-mekanism}}
RAW_MODS=${RAW_MODS//,/ }

WANT_GENERATORS=0
WANT_TOOLS=0
WANT_ADDITIONS=0

for token in $RAW_MODS; do
  case "$token" in
    mekanism)
      ;;
    mekanismgenerators|mekanism_generators|generators)
      WANT_GENERATORS=1
      ;;
    mekanismtools|mekanism_tools|tools)
      WANT_TOOLS=1
      ;;
    mekanismadditions|mekanism_additions|additions)
      WANT_ADDITIONS=1
      ;;
    all)
      WANT_GENERATORS=1
      WANT_TOOLS=1
      WANT_ADDITIONS=1
      ;;
    *)
      echo "tools/devrun/run.sh: unknown module '$token' (expected mekanism, mekanismgenerators, mekanismtools, mekanismadditions, or all)" >&2
      exit 2
      ;;
  esac
done

SELECTED_MODS=(mekanism)
FEATURES=()
if [ "$WANT_GENERATORS" -eq 1 ]; then
  SELECTED_MODS+=(mekanismgenerators)
  FEATURES+=(generators)
fi
if [ "$WANT_TOOLS" -eq 1 ]; then
  SELECTED_MODS+=(mekanismtools)
  FEATURES+=(tools)
fi
if [ "$WANT_ADDITIONS" -eq 1 ]; then
  SELECTED_MODS+=(mekanismadditions)
  FEATURES+=(additions)
fi

FEATURE_ARGS=()
if [ "${#FEATURES[@]}" -gt 0 ]; then
  FEATURE_CSV=$(IFS=,; echo "${FEATURES[*]}")
  FEATURE_ARGS=(--features "$FEATURE_CSV")
fi

# Map runtime mod ID -> crate folder under crates/ and carry_over.py folder under $CARRIED/.
mod_crate_dir() {
  case "$1" in
    mekanism) echo "mekanism" ;;
    mekanismgenerators) echo "mekanism-generators-mod" ;;
    mekanismtools) echo "mekanism-tools-mod" ;;
    mekanismadditions) echo "mekanism-additions-mod" ;;
    *) return 1 ;;
  esac
}

mod_carry_dir() {
  case "$1" in
    mekanism) echo "mekanism" ;;
    mekanismgenerators) echo "mekanism_generators" ;;
    mekanismtools) echo "mekanism_tools" ;;
    mekanismadditions) echo "mekanism_additions" ;;
    *) return 1 ;;
  esac
}

# shellcheck disable=SC2086 # CONFIG is a list of --config values
# The checkout's lock pins the registry versions the game build used; start from it so the devrun
# build reuses the game's artifacts instead of resolving newer ones. Delete it when main moves.
[ -f "$ROOT/tools/devrun/Cargo.lock" ] || cp "$ROOT/sunrise/Cargo.lock" "$ROOT/tools/devrun/Cargo.lock"
(cd "$ROOT/tools/devrun" &&
  CARGO_TARGET_DIR="$SLOT" cargo build --profile fast "${FEATURE_ARGS[@]}" ${CONFIG:-})

# Stage each selected module beside the executable: manifest plus carried and crate-authored
# assets/ and data/. Hard links only: `Package::read` refuses symbolic links anywhere inside a
# package.
rm -rf "$RUN"
for mod_id in "${SELECTED_MODS[@]}"; do
  crate_dir=$(mod_crate_dir "$mod_id")
  carry_dir=$(mod_carry_dir "$mod_id")
  dest="$RUN/sunrise-native-mods/$mod_id"
  mkdir -p "$dest"
  # Package::read validates the native source layout even for a linked game.
  source_dir="$ROOT/crates/$crate_dir"
  cp "$source_dir/sunrise-mod.toml" "$source_dir/Cargo.toml" "$dest/"
  cp -R "$source_dir/src" "$dest/"
  for dir in assets data; do
    if [ -d "$CARRIED/$carry_dir/$dir" ]; then
      cp -al "$CARRIED/$carry_dir/$dir" "$dest/"
    fi
    if [ -d "$ROOT/crates/$crate_dir/$dir" ]; then
      mkdir -p "$dest/$dir"
      cp -alf "$ROOT/crates/$crate_dir/$dir/." "$dest/$dir/"
    fi
  done
done
ln -f "$SLOT/fast/devrun" "$RUN/devrun" 2>/dev/null || cp "$SLOT/fast/devrun" "$RUN/devrun"

echo "modules: ${SELECTED_MODS[*]}" >&2
echo "run folder: $RUN" >&2
echo "game folder: $GAME_DIR (control socket $GAME_DIR/ctl.sock)" >&2
exec "$RUN/devrun" \
  --resources "$RESOURCES" --game-dir "$GAME_DIR" --home "$SUNRISE_HOME" \
  --offscreen --control --control-socket "$GAME_DIR/ctl.sock" "$@"
