"""P82 machine-family matrix suite tests.

Runs completely offline using only Python's standard library (and cross-checks directly against
`mekanism-src` when a local Java checkout is present):

- 100% enumeration coverage across all 74 machine/QIO variants (E1, E2, E3b, E3c, E3d, E4, E16)
  and 2 auxiliary menus (`digital_miner_config`, `qio_frequency_select_tile`).
- Strict 4-gate pass enforcement for `full_production_hook_game` (`server_marker`,
  `client_marker`, `disk_rows_ok`, `second_process_reopen_ok`): missing any gate MUST fail,
  never pass; unattempted / blocked cases remain `pending`.
- Co-viewer / two-process marker, E4 sparse-lane (empty lane 1), non-upgrade, transient QIO
  buffer, and historical-index/reopen Anvil `.mca` fixtures.
- Deterministic, byte-reproducible JSON and Markdown report serialization and CLI contracts.
"""
from __future__ import annotations

from copy import deepcopy
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parent
if str(PA) not in sys.path:
    sys.path.insert(0, str(PA))

from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from run import verify_markers  # noqa: E402
from runner_source import ROOT, Case, discover  # noqa: E402
from suite import (  # noqa: E402
    AUXILIARY_MENUS,
    FAMILY_ORDER,
    INCOMPLETE_LIVE_EVIDENCE,
    JAVA_EXPECTED_VARIANTS,
    JAVA_ORACLE_REVISION,
    MENUS_DIR,
    PINNED_SUNRISE_SHA,
    ProductionGameEvidence,
    build_matrix_report,
    evaluate_production_game_tier,
    render_markdown,
    serialize_report_json,
    variants_by_family,
    verify_java_oracle_against_source,
    verify_shipped_menu,
)


def _nbt_string(value: str) -> bytes:
    data = value.encode("utf-8")
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind: int, name: str, data: bytes) -> bytes:
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields: bytes) -> bytes:
    return b"".join(fields) + b"\0"


def _nbt_int(key: str, value: int) -> bytes:
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_list(key: str, rows: list[bytes]) -> bytes:
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _encode_nbt_value(key: str, value) -> bytes:
    if isinstance(value, Number):
        kinds = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}
        return _nbt_field(kinds[value.kind], key, struct.pack(">" + value.kind, value.value))
    if isinstance(value, str):
        return _nbt_field(8, key, _nbt_string(value))
    if isinstance(value, dict):
        return _nbt_field(
            10,
            key,
            _nbt_compound(*(_encode_nbt_value(k, v) for k, v in value.items())),
        )
    raise TypeError(f"unsupported NBT value for {key!r}: {value!r}")


def _encode_item_row(slot: int, item_id: str, count: int, patch: dict | None = None) -> bytes:
    fields = [
        _nbt_field(1, "Slot", struct.pack(">b", slot)),
        _nbt_int("count", count),
        _nbt_field(8, "id", _nbt_string(item_id)),
    ]
    if patch is not None:
        fields.append(_encode_nbt_value("components", patch))
    return _nbt_compound(*fields)


def _encode_upgrade_row(slot: int, item_id: str, amount: int) -> bytes:
    return _nbt_compound(
        _nbt_field(1, "container", struct.pack(">b", slot)),
        _nbt_field(
            10,
            "stored",
            _nbt_compound(
                _nbt_field(
                    10,
                    "type",
                    _nbt_compound(
                        _nbt_field(8, "id", _nbt_string(item_id)),
                        _nbt_int("count", 1),
                    ),
                ),
                _nbt_field(4, "amount", struct.pack(">q", amount)),
            ),
        ),
    )


def _encode_be(
    pos: tuple[int, int, int],
    block: str,
    items_rows: list[tuple] | None = None,
    upgrade_rows: list[tuple[int, str, int]] | None = None,
) -> bytes:
    x, y, z = pos
    fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
    ]
    if items_rows is not None:
        fields.append(_nbt_list("Items", [_encode_item_row(*row) for row in items_rows]))
    if upgrade_rows is not None:
        fields.append(
            _nbt_field(
                10,
                "component_upgrade",
                _nbt_compound(_nbt_list("items", [_encode_upgrade_row(*row) for row in upgrade_rows])),
            )
        )
    return _nbt_compound(*fields)


def write_synthetic_region(directory: Path, chunk_pos: tuple[int, int], entities: list[bytes]) -> None:
    cx, cz = chunk_pos
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_list("block_entities", entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    offset = 4 * (cx % 32 + 32 * (cz % 32))
    sectors[offset:offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class JavaEnumerationAndMenus(unittest.TestCase):
    def test_java_enumeration_covers_all_74_variants_across_all_seven_families(self):
        by_family = variants_by_family()
        expected_counts = {
            "E1": 7,
            "E2": 8,
            "E3b": 2,
            "E3c": 8,
            "E3d": 8,
            "E4": 36,
            "E16": 5,
        }
        self.assertEqual(tuple(by_family), FAMILY_ORDER)
        self.assertEqual({f: len(specs) for f, specs in by_family.items()}, expected_counts)
        self.assertEqual(len(JAVA_EXPECTED_VARIANTS), 74)

        blocks = [spec.block for spec in JAVA_EXPECTED_VARIANTS]
        cases = [spec.primary_case for spec in JAVA_EXPECTED_VARIANTS]
        self.assertEqual(len(set(blocks)), 74, "duplicate block IDs in oracle table")
        self.assertEqual(len(set(cases)), 74, "duplicate primary PA case names in oracle table")

        no_upgrade_blocks = {
            spec.block for spec in JAVA_EXPECTED_VARIANTS if not spec.supports_upgrades
        }
        self.assertEqual(
            no_upgrade_blocks,
            {
                "mekanism:seismic_vibrator",
                "mekanism:oredictionificator",
                "mekanism:fuelwood_heater",
                "mekanism:qio_drive_array",
                "mekanism:qio_dashboard",
                "mekanism:qio_redstone_adapter",
            },
        )
        self.assertEqual(sum(spec.supports_upgrades for spec in JAVA_EXPECTED_VARIANTS), 68)

        # Cross-check directly against local `mekanism-src` when available (runs offline too).
        env_src = os.environ.get("MEKANISM_SRC")
        candidates = [p for p in (Path(env_src) if env_src else None, ROOT / "mekanism-src") if p is not None]
        for candidate in candidates:
            if (candidate / "src/main/java/mekanism/common/registries/MekanismBlocks.java").is_file():
                errors = verify_java_oracle_against_source(candidate)
                self.assertEqual(errors, [], f"Java oracle mismatch against {candidate}: {errors}")
                break

    def test_all_74_shipped_menus_auxiliary_menus_and_staging_match_java_oracle(self):
        report = build_matrix_report(verify_staging=True)
        totals = report["totals"]
        self.assertEqual(totals["expected_variants"], 74)
        self.assertEqual(totals["shipped_menus_ok"], 74)
        self.assertEqual(totals["discovered_cases_ok"], 74)
        self.assertEqual(totals["auxiliary_menus"], len(AUXILIARY_MENUS))
        self.assertEqual(totals["auxiliary_menus_ok"], len(AUXILIARY_MENUS))
        self.assertEqual(totals["tiers"]["helper_unit"], {"pass": 74, "fail": 0, "missing": 0})
        self.assertEqual(
            totals["tiers"]["fixture_game"],
            {"pass": 1, "not_applicable": 73, "pending": 0, "fail": 0},
        )
        self.assertEqual(
            totals["tiers"]["full_production_hook_game"],
            {"pass": 0, "pending": 74, "fail": 0, "missing": 0},
        )
        self.assertEqual(report["failed_cases"], [])
        self.assertEqual(report["missing_cases"], [])
        # All 74 primary cases + 11 canaries/aux cases = 85 pending production-game cases.
        self.assertEqual(len(report["pending_cases"]), 85)
        for row in report["variants"]:
            self.assertTrue(row["fixed_layout_notes"], f"missing fixed_layout_notes on {row['block']}")

    def test_shipped_menu_drift_is_detected_and_reported_by_exact_case(self):
        oredict_spec = next(
            spec for spec in JAVA_EXPECTED_VARIANTS if spec.block == "mekanism:oredictionificator"
        )
        with TemporaryDirectory() as tmp:
            menus = Path(tmp)
            shutil.copytree(MENUS_DIR, menus, dirs_exist_ok=True)
            # Inject invented upgrade prefix onto oredictionificator (forbidden by Java).
            tampered = json.loads((menus / "oredictionificator.json").read_text())
            tampered["slots"] = 4
            tampered["block_slots"] = [None, None, 0, 1]
            (menus / "oredictionificator.json").write_text(json.dumps(tampered))

            errors = verify_shipped_menu(oredict_spec, menus_dir=menus)
            self.assertTrue(errors, "invented upgrade slots on oredictionificator must fail")
            report = build_matrix_report(menus_dir=menus)
            self.assertEqual(report["totals"]["shipped_menus_ok"], 73)
            self.assertEqual(report["totals"]["tiers"]["helper_unit"]["fail"], 1)
            failed_names = [entry["case"] for entry in report["failed_cases"]]
            self.assertIn("e3d-oredictionificator", failed_names)

    def test_missing_and_invalid_discovered_cases_are_flagged_by_exact_name(self):
        discovered = dict(discover())
        discovered.pop("e4-ultimate_sawing_factory")
        discovered.pop("e2-washer")
        # Tamper a non-upgrade case to invent upgrade rows.
        bad_oredict_case, bad_obs = discovered["e3d-oredictionificator"]
        discovered["e3d-oredictionificator"] = (
            Case(
                bad_oredict_case.block,
                bad_oredict_case.handlers,
                (upgrade(1, "minecraft:iron_ingot", 1),),
            ),
            bad_obs,
        )

        report = build_matrix_report(discovered=discovered)
        self.assertEqual(report["missing_cases"], ["e2-washer", "e4-ultimate_sawing_factory"])
        self.assertEqual(report["totals"]["tiers"]["helper_unit"]["missing"], 1)
        self.assertEqual(report["totals"]["tiers"]["full_production_hook_game"]["missing"], 1)
        self.assertIn(
            "e3d-oredictionificator",
            [entry["case"] for entry in report["failed_cases"]],
        )


class StrictProductionGamePassGate(unittest.TestCase):
    def test_missing_any_single_gate_fails_and_never_passes(self):
        # 1. No evidence -> pending (never pass), preserves exact engine blocker.
        pending = evaluate_production_game_tier("e1-clay", True, None)
        self.assertEqual(pending["status"], "pending")
        self.assertEqual(pending["reason"], INCOMPLETE_LIVE_EVIDENCE)

        # 2. Unattempted evidence -> pending (never pass).
        unattempted = evaluate_production_game_tier(
            "e1-clay",
            True,
            ProductionGameEvidence(case_name="e1-clay", attempted=False, blocker="MissingHolder"),
        )
        self.assertEqual(unattempted["status"], "pending")

        # 3. Missing ANY of the 4 required gates MUST fail.
        for missing_gate in (
            "server_marker",
            "client_marker",
            "disk_rows_ok",
            "second_process_reopen_ok",
        ):
            with self.subTest(missing_gate=missing_gate):
                kwargs = {
                    "case_name": "e1-clay",
                    "attempted": True,
                    "server_marker": True,
                    "client_marker": True,
                    "disk_rows_ok": True,
                    "second_process_reopen_ok": True,
                }
                kwargs[missing_gate] = False
                result = evaluate_production_game_tier(
                    "e1-clay", True, ProductionGameEvidence(**kwargs)
                )
                self.assertEqual(result["status"], "fail")
                self.assertEqual(result["failed_gates"], [missing_gate])

        # 4. Explicit failure_reason or blocker on an attempted run MUST fail even if all 4 True.
        for extra in ({"failure_reason": "menu refused: MissingHolder"}, {"blocker": "held"}):
            with self.subTest(extra=extra):
                result = evaluate_production_game_tier(
                    "e1-clay",
                    True,
                    ProductionGameEvidence(
                        case_name="e1-clay",
                        attempted=True,
                        server_marker=True,
                        client_marker=True,
                        disk_rows_ok=True,
                        second_process_reopen_ok=True,
                        **extra,
                    ),
                )
                self.assertEqual(result["status"], "fail")

        # 5. All four gates True with no failure/blocker -> pass.
        passed = evaluate_production_game_tier(
            "e1-clay",
            True,
            ProductionGameEvidence(
                case_name="e1-clay",
                attempted=True,
                server_marker=True,
                client_marker=True,
                disk_rows_ok=True,
                second_process_reopen_ok=True,
            ),
        )
        self.assertEqual(passed["status"], "pass")
        self.assertEqual(passed["failed_gates"], [])

    def test_n62_fixture_game_pass_never_promotes_full_production_hook_game(self):
        report = build_matrix_report()
        chamber = next(
            row for row in report["variants"] if row["block"] == "mekanism:enrichment_chamber"
        )
        self.assertEqual(chamber["tiers"]["helper_unit"]["status"], "pass")
        self.assertEqual(chamber["tiers"]["fixture_game"]["status"], "pass")
        self.assertEqual(chamber["tiers"]["fixture_game"]["case"], "n62")
        self.assertEqual(chamber["tiers"]["full_production_hook_game"]["status"], "pending")


class CoViewerSparseAndHistoricalFixtures(unittest.TestCase):
    def test_two_process_co_viewer_markers_reject_refusal_and_missing_reopen_client(self):
        with TemporaryDirectory() as tmp:
            open0 = Path(tmp) / "open-0"
            open1 = Path(tmp) / "open-1"
            # Refused opening on pinned port-integration@8d3bb1e17ab must fail marker check.
            open0.write_text("menu refused: MissingHolder")
            with self.assertRaises(AssertionError):
                verify_markers(open0, "first open")

            # Clean first open + clean reopen require both server and client markers per process.
            open0.write_text("first open")
            open0.with_suffix(".client").write_text("synced")
            verify_markers(open0, "first open")

            open1.write_text("reopen")
            with self.assertRaisesRegex(AssertionError, "open-1.client"):
                verify_markers(open1, "reopen")
            open1.with_suffix(".client").write_text("synced")
            verify_markers(open1, "reopen")

    def test_sparse_lane_e4_historical_index_and_non_upgrade_anvil_region_fixtures(self):
        with TemporaryDirectory() as tmp:
            region = Path(tmp)
            # Chunk (-33, -1) -> negative region r.-2.-1.mca.
            factory_pos = (-513, 70, -3)
            chamber_pos = (-514, 70, -3)
            oredict_pos = (-515, 70, -3)
            exporter_pos = (-516, 70, -3)

            historical_patch = {"minecraft:custom_data": {"legacy_slot": Number("h", 4)}}
            write_synthetic_region(
                region,
                (-33, -1),
                [
                    # 1. Sparse E4 factory: lane 0 occupied (0), lane 1 {3,4,5} EMPTY, lane 2 (7,8),
                    #    independent upgrade output at component index 1.
                    _encode_be(
                        factory_pos,
                        "mekanism:basic_sawing_factory",
                        items_rows=[
                            (0, "minecraft:stone", 1),
                            (7, "minecraft:oak_planks", 1),
                            (8, "minecraft:stick", 3),
                        ],
                        upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                    ),
                    # 2. Historical-index E1 chamber: current handler 1 + legacy slot 4 with patch,
                    #    beside independent component_upgrade.items index 1.
                    _encode_be(
                        chamber_pos,
                        "mekanism:enrichment_chamber",
                        items_rows=[
                            (1, "minecraft:stone", 3),
                            (4, "minecraft:redstone", 1, historical_patch),
                        ],
                        upgrade_rows=[(1, "minecraft:iron_ingot", 4)],
                    ),
                    # 3. Non-upgrade E3d Oredictionificator: NO component_upgrade compound.
                    _encode_be(
                        oredict_pos,
                        "mekanism:oredictionificator",
                        items_rows=[(1, "minecraft:iron_ingot", 2)],
                        upgrade_rows=None,
                    ),
                    # 4. Transient-buffer E16 QIO Exporter: NO Items key; only upgrade index 1.
                    _encode_be(
                        exporter_pos,
                        "mekanism:qio_exporter",
                        items_rows=None,
                        upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                    ),
                ],
            )

            # Verify sparse E4 factory & reject polluted empty lane 1.
            factory_be = block_entity(region, factory_pos, "mekanism:basic_sawing_factory")
            expected_factory_items = (
                handler(0, "minecraft:stone", 1),
                handler(7, "minecraft:oak_planks", 1),
                handler(8, "minecraft:stick", 3),
            )
            expected_factory_upg = (upgrade(1, "minecraft:iron_ingot", 3),)
            verify_storage(factory_be, expected_factory_items, expected_factory_upg)
            polluted = deepcopy(factory_be)
            polluted["Items"].append(handler(3, "minecraft:stone", 1))
            with self.assertRaises(AssertionError):
                verify_storage(polluted, expected_factory_items, expected_factory_upg)

            # Verify historical-index preservation & reject tag-width drift or uppercase Items.
            chamber_be = block_entity(region, chamber_pos, "mekanism:enrichment_chamber")
            expected_chamber_items = (
                handler(1, "minecraft:stone", 3),
                handler(4, "minecraft:redstone", 1, historical_patch),
            )
            expected_chamber_upg = (upgrade(1, "minecraft:iron_ingot", 4),)
            verify_storage(chamber_be, expected_chamber_items, expected_chamber_upg)
            bad_width = deepcopy(chamber_be)
            bad_width["Items"][1]["components"]["minecraft:custom_data"]["legacy_slot"] = Number(
                "i", 4
            )
            with self.assertRaises(AssertionError):
                verify_storage(bad_width, expected_chamber_items, expected_chamber_upg)
            bad_case = deepcopy(chamber_be)
            bad_case["component_upgrade"]["Items"] = bad_case["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(bad_case, expected_chamber_items, expected_chamber_upg)

            # Verify non-upgrade oredictionificator rejects invented upgrades.
            oredict_be = block_entity(region, oredict_pos, "mekanism:oredictionificator")
            verify_storage(oredict_be, (handler(1, "minecraft:iron_ingot", 2),), ())
            invented_upg = deepcopy(oredict_be)
            invented_upg["component_upgrade"] = {"items": [upgrade(1, "minecraft:iron_ingot", 1)]}
            with self.assertRaises(AssertionError):
                verify_storage(invented_upg, (handler(1, "minecraft:iron_ingot", 2),), ())

            # Verify QIO exporter rejects leaked transient buffer row in Items.
            exporter_be = block_entity(region, exporter_pos, "mekanism:qio_exporter")
            self.assertNotIn("Items", exporter_be)
            verify_storage(exporter_be, (), (upgrade(1, "minecraft:iron_ingot", 3),))
            leaked_buf = deepcopy(exporter_be)
            leaked_buf["Items"] = [handler(0, "minecraft:stone", 4)]
            with self.assertRaises(AssertionError):
                verify_storage(leaked_buf, (), (upgrade(1, "minecraft:iron_ingot", 3),))


class ReproducibleReportsAndCli(unittest.TestCase):
    def test_deterministic_json_and_markdown_serialization(self):
        fixed = dict(
            port_sha="9d339f27038067e6188996e73b25a599e7e87c45",
            sunrise_sha=PINNED_SUNRISE_SHA,
            java_sha=JAVA_ORACLE_REVISION,
        )
        r1 = build_matrix_report(**fixed)
        r2 = build_matrix_report(**fixed)
        self.assertEqual(serialize_report_json(r1), serialize_report_json(r2))
        self.assertEqual(render_markdown(r1), render_markdown(r2))

        for required_key in (
            "schema_version",
            "shas",
            "blocker",
            "totals",
            "families",
            "failed_cases",
            "missing_cases",
            "pending_cases",
            "auxiliary_menus",
            "variants",
        ):
            self.assertIn(required_key, r1)
        self.assertEqual(r1["shas"]["port_sha"], fixed["port_sha"])
        self.assertEqual(r1["shas"]["sunrise_sha"], PINNED_SUNRISE_SHA)
        self.assertEqual(r1["shas"]["java_sha"], JAVA_ORACLE_REVISION)

    def test_cli_check_report_and_evidence_enforcement(self):
        with TemporaryDirectory() as tmp:
            out_json = Path(tmp) / "matrix.json"
            out_md = Path(tmp) / "matrix.md"
            ok = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(PA / "suite.py"),
                    "--check",
                    "--report",
                    str(out_json),
                    "--markdown",
                    str(out_md),
                ],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)
            parsed = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(parsed["totals"]["expected_variants"], 74)
            self.assertIn("# Mekanism Machine-Family PA Matrix Report (P82)", out_md.read_text())

            # --require-production-game MUST fail while production-game cases are pending.
            strict = subprocess.run(
                [sys.executable, "-B", str(PA / "suite.py"), "--require-production-game"],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertNotEqual(strict.returncode, 0)

            # Evidence file with an attempted case missing client_marker MUST fail --check.
            ev_path = Path(tmp) / "evidence.json"
            ev_path.write_text(
                json.dumps(
                    {
                        "cases": [
                            {
                                "case_name": "e1-enrichment_chamber",
                                "attempted": True,
                                "server_marker": True,
                                "client_marker": False,
                                "disk_rows_ok": True,
                                "second_process_reopen_ok": True,
                            }
                        ]
                    }
                )
            )
            failed_ev = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(PA / "suite.py"),
                    "--check",
                    "--evidence",
                    str(ev_path),
                ],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertNotEqual(failed_ev.returncode, 0)
            self.assertIn("e1-enrichment_chamber", failed_ev.stderr)


if __name__ == "__main__":
    unittest.main()
