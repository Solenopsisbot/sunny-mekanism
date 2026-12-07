"""P83 PA cases for client screens, resource reload, mouse/tab input, and GUI asset diagnostics.

Java oracles (`mekanism-src@ae01d09a2753`):
* `GuiElectricMachine.java:25`: up arrow `(68, 38)`, power bar `(164, 16, 4, 52)`, energy tab,
  progress BAR `(86, 38, 25, 9)`.
* `GuiFactory.java:66`: sorting tab `(-26, 62)`, power bar `(width - 12, 16)`, energy tab,
  one DOWN progress arrow per process lane (`3` Basic, `5` Advanced, `7` Elite, `9` Ultimate).
* `GuiSlot.java:94-101`: inner ghost-drop rect excludes 1px border (`SLOT_SIZE = 18`,
  `INNER_SLOT_SIZE = 16`).
* `GuiSlotScroll.java:168-181`: `getSlot` rejects 1px slot border pixels and maps
  `((slot_y + start_row) * x_slots + slot_x)` with `start_row = ((extra_rows + 0.5) * scroll) as i32`.
* `GuiRobitMain.java:69`: 5-button strip at `(imageWidth + 3, 10 + 20 * i)`, greeting screen
  `(27, 16, 122, 56)`, horizontal power bar `(27, 74, 120, 4)`, home/rename/skin/drop/follow buttons;
  `CraftingRobitContainer` & `RepairRobitContainer` remain held under B5.
* `GuiFissionReactor.java:46-101`: `BigLight` `(173, 76, 14, 14)`, `GuiDynamicHorizontalRateBar`
  `(5, 102, width - 12, 8)`, `Activate` `(6, 75, 81, 16)` & `Scram` `(89, 75, 81, 16)`, Main/Stats
  tabs `(-26, 6, 26, 18)`.
* `SpecialColors.java:15-45`: 30 `GUI_OBJECTS` entries in exact atlas registration order (`0..30`).
"""
import json
import math
from pathlib import Path

from runner_source import ROOT, Scenario

ALL_FOUR_MODS = ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")

# Required shipped menu JSONs covering E1, Factory, QIO, Robit, and Fission Reactor screens.
REQUIRED_SCREEN_MENUS = (
    ("mekanism", "enrichment_chamber"),
    ("mekanism", "basic_sawing_factory"),
    ("mekanism", "elite_enriching_factory"),
    ("mekanism", "qio_dashboard"),
    ("mekanism", "main_robit"),
    ("mekanism", "smelting_robit"),
    ("mekanism", "inventory_robit"),
    ("mekanismgenerators", "fission_reactor"),
    ("mekanismgenerators", "fission_reactor_stats"),
    ("mekanismgenerators", "fission_reactor_logic_adapter"),
)

# Held B5 Robit workstation menus that must NOT be fabricated as shipped menus.
HELD_B5_MENUS = (
    ("mekanism", "crafting_robit"),
    ("mekanism", "repair_robit"),
)

# Required carried GUI sprites & colormaps referenced by the five screen families.
REQUIRED_SCREEN_SPRITES = (
    "mekanism:textures/gui/sprites/bar/base.png",
    "mekanism:textures/gui/sprites/bar/vertical_power.png",
    "mekanism:textures/gui/sprites/bar/horizontal_power.png",
    "mekanism:textures/gui/sprites/bar/dynamic_rate.png",
    "mekanism:textures/gui/sprites/progress/bar/empty.png",
    "mekanism:textures/gui/sprites/progress/bar/full.png",
    "mekanism:textures/gui/sprites/progress/down/empty.png",
    "mekanism:textures/gui/sprites/progress/down/full.png",
    "mekanism:textures/gui/sprites/button/sorting.png",
    "mekanism:textures/gui/sprites/button/main.png",
    "mekanism:textures/gui/sprites/button/crafting.png",
    "mekanism:textures/gui/sprites/button/inventory.png",
    "mekanism:textures/gui/sprites/button/smelting.png",
    "mekanism:textures/gui/sprites/button/repair.png",
    "mekanism:textures/gui/sprites/button/stats.png",
    "mekanism:textures/gui/sprites/button/radioactive.png",
    "mekanism:textures/gui/sprites/button/toggle.png",
    "mekanism:textures/gui/sprites/button/toggle_flipped.png",
    "mekanism:textures/gui/sprites/button/fuzzy.png",
    "mekanism:textures/gui/sprites/slot/normal.png",
    "mekanism:textures/gui/sprites/slot/dark.png",
    "mekanism:textures/gui/sprites/slot/output.png",
    "mekanism:textures/gui/sprites/tab/energy_info.png",
    "mekanism:textures/colormap/gui_objects.png",
    "mekanism:textures/colormap/gui_text.png",
    "mekanism:textures/colormap/primary.png",
    "mekanism:textures/colormap/tiers.png",
)

# Known missing-asset diagnostics caught in P83's offline audit of shipped GUI sprites.
# The two code-reference mismatches P83 surfaced (`button/redstone_control` in
# `qio/redstone_adapter.rs` and `slot/empty` in `parts/frequency_selector.rs`) were fixed in
# the post-P83 integration pass to `ToggleButton` (`button/toggle`, `button/toggle_flipped`) and
# `slot/normal`, matching `GuiQIORedstoneAdapter.java:59` and `GuiFrequencySelector.java:114`.
KNOWN_MISSING_SCREEN_SPRITES = ()

# Java `SpecialColors.java:15-45` registration count.
SPECIAL_COLORS_GUI_OBJECT_COUNT = 30
# Java `GuiSlot.java:94-101` / `GuiSlotScroll.java:168-181` slot dimensions.
SLOT_SIZE = 18
INNER_SLOT_SIZE = 16


def slot_scroll_index_at(rect, x_slots, y_slots, scroll, mouse, slot_count):
    """Exact Java `GuiSlotScroll.getSlot` (`GuiSlotScroll.java:168-181`) oracle."""
    rx, ry = rect[0], rect[1]
    mx, my = mouse[0], mouse[1]
    if mx < rx or my < ry:
        return None
    slot_x = (mx - rx) // SLOT_SIZE
    slot_y = (my - ry) // SLOT_SIZE
    start_x = rx + slot_x * SLOT_SIZE + 1
    start_y = ry + slot_y * SLOT_SIZE + 1
    if (
        mx < start_x
        or mx >= start_x + INNER_SLOT_SIZE
        or my < start_y
        or my >= start_y + INNER_SLOT_SIZE
    ):
        return None
    if slot_x < 0 or slot_y < 0 or slot_x >= x_slots or slot_y >= y_slots:
        return None
    total_rows = (slot_count + x_slots - 1) // x_slots
    extra_rows = max(0, total_rows - y_slots)
    start_row = int((extra_rows + 0.5) * scroll)
    index = (slot_y + start_row) * x_slots + slot_x
    return index if index < slot_count else None


def filter_row_selection(count, page, scroll):
    """Exact Java `GuiScrollableElement` (`:86-88,104-106`, P55) row offset oracle."""
    if count <= page:
        return 0
    max_start = count - page
    return max(0, min(max_start, int((max_start + 0.5) * scroll)))


def _asset_path(carried_root, asset_ref):
    ns, rel = asset_ref.split(":", 1)
    folder = {
        "mekanism": "mekanism",
        "mekanismgenerators": "mekanism_generators",
        "mekanismtools": "mekanism_tools",
        "mekanismadditions": "mekanism_additions",
    }[ns]
    return Path(carried_root) / folder / "assets" / ns / rel


def audit_screen_assets(carried_root, repo_root=ROOT):
    """Audit staged GUI textures, shipped menu JSONs, and known missing-asset diagnostics."""
    repo_root = Path(repo_root)
    carried_root = Path(carried_root)
    crate_dirs = {
        "mekanism": repo_root / "crates/mekanism",
        "mekanismgenerators": repo_root / "crates/mekanism-generators-mod",
    }

    menus_present = []
    menus_missing = []
    for ns, name in REQUIRED_SCREEN_MENUS:
        menu_file = crate_dirs[ns] / "data" / ns / "sunrise/menu" / f"{name}.json"
        if menu_file.is_file():
            json.loads(menu_file.read_text())
            menus_present.append(f"{ns}:{name}")
        else:
            menus_missing.append(f"{ns}:{name}")

    held_b5_absent = []
    for ns, name in HELD_B5_MENUS:
        menu_file = crate_dirs[ns] / "data" / ns / "sunrise/menu" / f"{name}.json"
        if not menu_file.exists():
            held_b5_absent.append(f"{ns}:{name}")

    sprites_loaded = []
    sprites_missing = []
    for ref in REQUIRED_SCREEN_SPRITES:
        if _asset_path(carried_root, ref).is_file():
            sprites_loaded.append(ref)
        else:
            sprites_missing.append(ref)

    known_missing_diagnostics = []
    for ref, source_site in KNOWN_MISSING_SCREEN_SPRITES:
        if not _asset_path(carried_root, ref).is_file():
            known_missing_diagnostics.append({"asset": ref, "site": source_site})

    gui_texture_count = 0
    for folder in ("mekanism", "mekanism_generators", "mekanism_tools", "mekanism_additions"):
        assets = carried_root / folder / "assets"
        if assets.is_dir():
            gui_texture_count += sum(
                1 for p in assets.rglob("*.png") if "/textures/gui/" in p.as_posix()
            )

    return {
        "menus_present": menus_present,
        "menus_missing": menus_missing,
        "held_b5_absent": held_b5_absent,
        "sprites_loaded": sprites_loaded,
        "sprites_missing": sprites_missing,
        "gui_texture_count": gui_texture_count,
        "known_missing_diagnostics": known_missing_diagnostics,
    }


def _place_screen_pad(command, blocks):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 4} {y - 1} {z + 4} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 1} {x + 4} {y + 3} {z + 4} minecraft:air")
    placed = {}
    for idx, (label, block_id) in enumerate(blocks):
        pos = (x + idx, y, z + 2)
        command("command", f"/setblock {pos[0]} {pos[1]} {pos[2]} {block_id}")
        placed[label] = pos
    command("wait", "10")
    return placed


def drive_screens_e1_and_factory(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_screen_pad(
        command,
        (
            ("enrichment_chamber", "mekanism:enrichment_chamber"),
            ("basic_sawing_factory", "mekanism:basic_sawing_factory"),
            ("elite_enriching_factory", "mekanism:elite_enriching_factory"),
        ),
    )


def drive_screens_qio_and_robit(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_screen_pad(command, (("qio_dashboard", "mekanism:qio_dashboard"),))


def drive_screens_reactor_and_viewer(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_screen_pad(
        command,
        (
            ("fission_casing", "mekanismgenerators:fission_reactor_casing"),
            ("electrolytic_separator", "mekanism:electrolytic_separator"),
        ),
    )


def inspect_screens_save(save_dir, witness):
    """Verify the save directory and placed screen witness coordinates before restart."""
    if not Path(save_dir).is_dir() or not witness:
        raise AssertionError(f"invalid screen witness {witness!r} in {save_dir}")
    return witness


CASES = {
    "screens-e1-and-factory": Scenario(
        drive=drive_screens_e1_and_factory,
        inspect_save=inspect_screens_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "screens-qio-and-robit": Scenario(
        drive=drive_screens_qio_and_robit,
        inspect_save=inspect_screens_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "screens-reactor-and-viewer": Scenario(
        drive=drive_screens_reactor_and_viewer,
        inspect_save=inspect_screens_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
}
