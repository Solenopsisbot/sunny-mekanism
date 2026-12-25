#!/usr/bin/env python3
"""Package Sunny Mekanism's four native Rust modules into Sunrise `.smod` archives.

Each `.smod` is a deterministic zip containing:
  - `sunrise-mod.toml` (validated manifest, optional `--sunrise-commit` pin override)
  - `icon.png` (96x96 MIT Mekanism icon, <= 256 KiB)
  - `LICENSE` (MIT license with upstream Mekanism attribution)
  - `Cargo.lock` (workspace registry pins for Sunrise native builds)
  - `Cargo.toml` + `src/**` for the root mod crate, rewritten for Sunrise's native SDK:
      * `[workspace]` inheritance (`edition.workspace`, `license.workspace`) expanded
      * `sunrise-mod-api` path rewritten to `.sunrise/sdk/api/crates/sunrise-mod-api`
      * `[dev-dependencies]` removed (and `tests/` / `PORTING.md` omitted)
      * local workspace dependencies moved under `crates/<crate>/`
      * for addon modules (`mekanismgenerators`, `mekanismtools`, `mekanismadditions`),
        the root `mekanism` Cargo dependency is stripped because Sunrise's native builder
        injects it automatically from `[dependencies] mekanism = ...` in `sunrise-mod.toml`
  - `crates/<dep>/{Cargo.toml,src/**}` for the transitive local production dependency closure
  - `assets/**` and `data/**` merging carried MIT resources (from `tools/carry_over.py`,
    when `--carried` is given) with crate-authored `data/**` (e.g. `data/<ns>/sunrise/menu/`),
    enforcing Sunrise's content path and namespace fence rules.

Usage:
    python3 tools/package_smod.py --carried mods --out target/smod
    python3 tools/package_smod.py --modules mekanism --out target/smod
    python3 tools/package_smod.py --sdk-modules --out target/sdk-smod
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib
import zipfile

REPO = Path(__file__).resolve().parent.parent
SDK_API_PATH = ".sunrise/sdk/api/crates/sunrise-mod-api"
ZIP_FIXED_DATE = (2026, 1, 1, 0, 0, 0)
ZIP_FILE_MODE = 0o100644 << 16
MAX_ICON_BYTES = 256 * 1024

NOT_PACKAGED_DIRS = frozenset({".git", "target", ".sunrise", ".cargo", "__pycache__"})
PLAIN_CONTENT_CHARS = frozenset("abcdefghijklmnopqrstuvwxyz0123456789_.-")
SHARED_TAG_NAMESPACES = frozenset({"minecraft", "c", "neoforge"})
RECIPE_PRIORITIES_PATH = "data/neoforge/recipe_priorities.json"
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
MANIFEST_SUNRISE_RE = re.compile(r'^(sunrise\s*=\s*)"[0-9a-f]{40}"(\s*(?:#.*)?)$', re.MULTILINE)


@dataclass(frozen=True)
class ModuleSpec:
    mod_id: str
    crate_dir: str
    carry_dir: str
    strip_root_deps: tuple[str, ...] = ()


MODULES: dict[str, ModuleSpec] = {
    "mekanism": ModuleSpec(
        mod_id="mekanism",
        crate_dir="mekanism",
        carry_dir="mekanism",
    ),
    "mekanismgenerators": ModuleSpec(
        mod_id="mekanismgenerators",
        crate_dir="mekanism-generators-mod",
        carry_dir="mekanism_generators",
        strip_root_deps=("mekanism",),
    ),
    "mekanismtools": ModuleSpec(
        mod_id="mekanismtools",
        crate_dir="mekanism-tools-mod",
        carry_dir="mekanism_tools",
        strip_root_deps=("mekanism",),
    ),
    "mekanismadditions": ModuleSpec(
        mod_id="mekanismadditions",
        crate_dir="mekanism-additions-mod",
        carry_dir="mekanism_additions",
        strip_root_deps=("mekanism",),
    ),
}


def workspace_package_defaults(repo: Path) -> dict[str, object]:
    root_toml = tomllib.loads((repo / "Cargo.toml").read_text(encoding="utf-8"))
    return dict(root_toml.get("workspace", {}).get("package", {}))


def _toml_value(value: object) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, str):
        return json.dumps(value)
    if isinstance(value, list):
        return "[" + ", ".join(_toml_value(item) for item in value) + "]"
    if isinstance(value, dict):
        items = [f"{k} = {_toml_value(v)}" for k, v in value.items()]
        return "{ " + ", ".join(items) + " }"
    raise TypeError(f"unsupported TOML value type: {type(value).__name__}")


def _toml_key(key: str) -> str:
    if re.fullmatch(r"[A-Za-z0-9_-]+", key):
        return key
    return json.dumps(key)


def _rewrite_dependency(
    dep_key: str,
    spec: object,
    *,
    is_root: bool,
    crate_name: str,
) -> tuple[object, str | None]:
    """Rewrite one `[dependencies]` entry. Returns `(new_spec, local_crate_dir_or_None)`."""
    if isinstance(spec, str):
        return spec, None
    if not isinstance(spec, dict):
        raise ValueError(f"{crate_name}: dependency {dep_key!r} must be a string or table")

    out = dict(spec)
    pkg = str(out.get("package", dep_key))
    if pkg == "sunrise-mod-api":
        # Sunrise's native builder requires the exact SDK path in every crate of the closure.
        out = {k: v for k, v in out.items() if k not in ("path", "git", "rev", "branch", "tag", "workspace")}
        out["path"] = SDK_API_PATH
        return out, None

    if "path" in out:
        raw_path = str(out["path"])
        if raw_path.startswith("../") and not raw_path.startswith("../../"):
            target_dir = raw_path[3:]
            if "/" in target_dir or target_dir in ("", ".", ".."):
                raise ValueError(f"{crate_name}: unsupported local path dependency {dep_key}={raw_path!r}")
            out["path"] = f"crates/{target_dir}" if is_root else f"../{target_dir}"
            return out, target_dir
        raise ValueError(
            f"{crate_name}: unsupported external path dependency {dep_key}={raw_path!r} in packaged .smod"
        )

    for forbidden in ("git", "rev", "branch", "tag", "registry", "registry-index", "workspace"):
        if forbidden in out:
            raise ValueError(f"{crate_name}: forbidden dependency selector {forbidden!r} on {dep_key!r}")
    return out, None


def rewrite_crate_manifest(
    crate_toml_path: Path,
    workspace_defaults: dict[str, object],
    *,
    is_root: bool,
    strip_deps: tuple[str, ...] = (),
) -> tuple[str, list[str]]:
    """Render a standalone Cargo.toml (no `[workspace]`, no `[dev-dependencies]`) and return
    `(toml_text, direct_local_crate_dirs)`."""
    data = tomllib.loads(crate_toml_path.read_text(encoding="utf-8"))
    crate_dir_name = crate_toml_path.parent.name

    if "workspace" in data:
        raise ValueError(f"{crate_toml_path}: [workspace] is not allowed inside a packaged crate")
    for forbidden in ("patch", "replace"):
        if forbidden in data:
            raise ValueError(f"{crate_toml_path}: [{forbidden}] is not allowed inside a packaged crate")

    package = dict(data.get("package", {}))
    if not package.get("name"):
        raise ValueError(f"{crate_toml_path}: missing [package].name")
    for key, value in list(package.items()):
        if isinstance(value, dict) and value.get("workspace") is True:
            if key not in workspace_defaults:
                raise ValueError(f"{crate_toml_path}: unknown workspace package key {key!r}")
            package[key] = workspace_defaults[key]

    lines: list[str] = ["[package]"]
    for key, value in package.items():
        lines.append(f"{_toml_key(key)} = {_toml_value(value)}")

    if "lib" in data:
        lines.append("")
        lines.append("[lib]")
        for key, value in data["lib"].items():
            lines.append(f"{_toml_key(key)} = {_toml_value(value)}")

    if "features" in data:
        lines.append("")
        lines.append("[features]")
        for key, value in data["features"].items():
            lines.append(f"{_toml_key(key)} = {_toml_value(value)}")

    local_deps: list[str] = []
    strip_set = set(strip_deps) if is_root else set()

    for section in ("dependencies", "build-dependencies"):
        raw_deps = data.get(section)
        if not raw_deps:
            continue
        rendered_deps: list[tuple[str, object]] = []
        for dep_key, spec in raw_deps.items():
            if dep_key in strip_set:
                continue
            rewritten, local_dir = _rewrite_dependency(
                dep_key,
                spec,
                is_root=is_root,
                crate_name=crate_dir_name,
            )
            if local_dir is not None:
                local_deps.append(local_dir)
            rendered_deps.append((dep_key, rewritten))

        if rendered_deps:
            lines.append("")
            lines.append(f"[{section}]")
            for dep_key, spec in rendered_deps:
                lines.append(f"{_toml_key(dep_key)} = {_toml_value(spec)}")

    return "\n".join(lines) + "\n", sorted(set(local_deps))


def collect_crate_closure(
    repo: Path,
    spec: ModuleSpec,
    workspace_defaults: dict[str, object],
    *,
    manifests_only: bool = False,
) -> tuple[dict[str, bytes], list[str]]:
    """Collect the root crate + transitive local dependency closure as `{archive_path: bytes}`."""
    crates_root = repo / "crates"
    archive_files: dict[str, bytes] = {}
    visited: set[str] = set()
    queue: list[tuple[str, bool]] = [(spec.crate_dir, True)]

    while queue:
        crate_dir, is_root = queue.pop(0)
        if crate_dir in visited:
            continue
        visited.add(crate_dir)

        src_crate_path = crates_root / crate_dir
        cargo_toml = src_crate_path / "Cargo.toml"
        if not cargo_toml.is_file():
            raise FileNotFoundError(f"missing local dependency crate manifest: {cargo_toml}")

        rewritten_toml, local_deps = rewrite_crate_manifest(
            cargo_toml,
            workspace_defaults,
            is_root=is_root,
            strip_deps=spec.strip_root_deps,
        )
        prefix = "" if is_root else f"crates/{crate_dir}/"
        archive_files[f"{prefix}Cargo.toml"] = rewritten_toml.encode("utf-8")

        for dep_dir in local_deps:
            if dep_dir not in visited:
                queue.append((dep_dir, False))

        if manifests_only:
            continue
        src_dir = src_crate_path / "src"
        if not src_dir.is_dir():
            raise FileNotFoundError(f"missing src/ directory for crate {crate_dir}: {src_dir}")
        for path in sorted(src_dir.rglob("*")):
            if path.is_symlink():
                raise ValueError(f"symlink inside crate source is forbidden: {path}")
            if not path.is_file():
                continue
            rel = path.relative_to(src_crate_path).as_posix()
            if any(part in NOT_PACKAGED_DIRS for part in rel.split("/")):
                continue
            archive_files[f"{prefix}{rel}"] = path.read_bytes()

        build_rs = src_crate_path / "build.rs"
        if build_rs.is_file():
            archive_files[f"{prefix}build.rs"] = build_rs.read_bytes()

    return archive_files, sorted(visited)


def check_content_path_and_namespace(
    rel: str,
    mod_id: str,
    extra_namespaces: tuple[str, ...],
) -> None:
    """Enforce Sunrise `sunrise-mod-package::content::{check_path, check_namespace}` rules."""
    parts = rel.split("/")
    if len(parts) < 3 or parts[0] not in ("assets", "data"):
        raise ValueError(f"{rel!r}: content path must be assets/<ns>/... or data/<ns>/...")
    for part in parts[1:]:
        if not part or part in (".", "..") or any(ch not in PLAIN_CONTENT_CHARS for ch in part):
            raise ValueError(f"{rel!r}: invalid Sunrise resource-location path component {part!r}")

    top, namespace, rest = parts[0], parts[1], "/".join(parts[2:])
    owned = namespace == mod_id or namespace in extra_namespaces
    shared_tag = top == "data" and namespace in SHARED_TAG_NAMESPACES and rest.startswith("tags/")
    atlas = top == "assets" and namespace == "minecraft" and rest.startswith("atlases/")
    sunrise_tag = (
        top == "data"
        and namespace == "sunrise"
        and rest.startswith("tags/")
        and not any(seg == "class" for seg in rest.split("/")[2:3])
    )
    data_map = False
    if top == "data" and rest.startswith("data_maps/") and rest.endswith(".json"):
        inner = rest[len("data_maps/") : -len(".json")]
        if "/" in inner:
            dir_part, leaf = inner.split("/", 1)
            data_map = bool(dir_part and leaf and not leaf.endswith("/"))

    if not (owned or shared_tag or atlas or sunrise_tag or data_map or rel == RECIPE_PRIORITIES_PATH):
        raise ValueError(
            f"{rel!r}: violates Sunrise namespace fence for mod {mod_id!r} (namespaces={extra_namespaces})"
        )


def _check_binary_header(name: str, data: bytes) -> None:
    head = data[:1024]
    if head.startswith(b"\x7fELF"):
        raise ValueError(f"{name}: prebuilt ELF binary is forbidden in .smod source")
    if head[:4] in (
        b"\xfe\xed\xfa\xce",
        b"\xfe\xed\xfa\xcf",
        b"\xce\xfa\xed\xfe",
        b"\xcf\xfa\xed\xfe",
        b"\xca\xfe\xba\xbe",
        b"\xbe\xba\xfe\xca",
        b"\xca\xfe\xba\xbf",
        b"\xbf\xba\xfe\xca",
        b"\x00asm",
    ):
        raise ValueError(f"{name}: prebuilt binary/class/wasm header is forbidden in .smod source")
    if head.startswith(b"!<arch>\n"):
        raise ValueError(f"{name}: prebuilt ar archive is forbidden in .smod source")
    if head.startswith(b"MZ") and len(head) >= 0x40:
        pe_off = int.from_bytes(head[0x3C:0x40], "little")
        if head[pe_off : pe_off + 4] == b"PE\x00\x00":
            raise ValueError(f"{name}: prebuilt PE binary is forbidden in .smod source")


def _collect_content_tree(
    base: Path,
    dest: dict[str, bytes],
    *,
    mod_id: str,
    extra_namespaces: tuple[str, ...],
) -> None:
    for top in ("assets", "data"):
        root = base / top
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*")):
            if path.is_symlink():
                raise ValueError(f"symlink inside content tree is forbidden: {path}")
            if not path.is_file():
                continue
            rel = path.relative_to(base).as_posix()
            check_content_path_and_namespace(rel, mod_id, extra_namespaces)
            dest[rel] = path.read_bytes()


def package_module(
    repo: Path,
    spec: ModuleSpec,
    *,
    carried_root: Path | None,
    out_dir: Path,
    sunrise_commit: str | None = None,
    dry_run: bool = False,
    sdk_modules: bool = False,
) -> dict[str, object]:
    """Build and validate one `.smod` archive. Returns summary metadata."""
    crate_root = repo / "crates" / spec.crate_dir
    manifest_path = crate_root / "sunrise-mod.toml"
    manifest_text = manifest_path.read_text(encoding="utf-8")

    if sunrise_commit is not None:
        if not HEX40_RE.match(sunrise_commit):
            raise ValueError(f"--sunrise-commit must be 40 lowercase hex chars, got {sunrise_commit!r}")
        manifest_text, count = MANIFEST_SUNRISE_RE.subn(
            rf'\1"{sunrise_commit}"\2', manifest_text, count=1
        )
        if count != 1:
            raise ValueError(f"{manifest_path}: could not replace [native] sunrise pin")

    manifest = tomllib.loads(manifest_text)
    if manifest.get("id") != spec.mod_id:
        raise ValueError(f"{manifest_path}: expected id={spec.mod_id!r}, got {manifest.get('id')!r}")
    if "native" not in manifest:
        raise ValueError(f"{manifest_path}: missing [native] table")
    extra_namespaces = tuple(str(n) for n in manifest.get("namespaces", ()))

    workspace_defaults = workspace_package_defaults(repo)
    files: dict[str, bytes] = {}
    files["sunrise-mod.toml"] = manifest_text.encode("utf-8")

    # Sunrise reads registry pins from each bundle before resolving the install set.
    # Its registry plan ignores local workspace records and prefers compatible SDK pins.
    lock = repo / "Cargo.lock"
    if lock.is_symlink() or not lock.is_file():
        raise ValueError(f"{lock}: expected a regular workspace lockfile")
    files["Cargo.lock"] = lock.read_bytes()
    tomllib.loads(files["Cargo.lock"].decode("utf-8"))

    icon_path = crate_root / "icon.png"
    if not icon_path.is_file():
        icon_path = repo / "icon.png"
    if icon_path.is_file():
        icon_bytes = icon_path.read_bytes()
        if len(icon_bytes) > MAX_ICON_BYTES:
            raise ValueError(f"{icon_path}: icon exceeds {MAX_ICON_BYTES} bytes")
        if not icon_bytes.startswith(b"\x89PNG\r\n\x1a\n"):
            raise ValueError(f"{icon_path}: icon.png must be a PNG file")
        files["icon.png"] = icon_bytes

    license_path = repo / "LICENSE"
    if license_path.is_file():
        files["LICENSE"] = license_path.read_bytes()

    source_files, crates = collect_crate_closure(repo, spec, workspace_defaults)
    if sdk_modules:
        if __package__:
            from .smod_modules import as_modules
        else:
            from smod_modules import as_modules

        core_helpers = set()
        if spec.strip_root_deps:
            core = MODULES["mekanism"]
            core_manifest = tomllib.loads(
                (repo / "crates" / core.crate_dir / "sunrise-mod.toml").read_text(encoding="utf-8")
            )
            if manifest["version"] != core_manifest["version"]:
                raise ValueError(f"{spec.mod_id}: shared modules require matching core version")
            if sunrise_commit:
                core_manifest["native"]["sunrise"] = sunrise_commit
            if manifest["native"] != core_manifest["native"]:
                raise ValueError(f"{spec.mod_id}: shared modules require matching native pins")
            requirement = manifest["dependencies"]["mekanism"]
            exact = "=" + core_manifest["version"]
            if requirement != exact:
                minor = core_manifest["version"].rsplit(".", 1)[0]
                if requirement != "^" + minor:
                    raise ValueError(f"{spec.mod_id}: unsupported core requirement {requirement}")
                text, count = re.subn(
                    rf'^(mekanism\s*=\s*)"{re.escape(requirement)}"$',
                    rf'\1"{exact}"', manifest_text, flags=re.MULTILINE
                )
                if count != 1:
                    raise ValueError(f"{spec.mod_id}: cannot pin core dependency")
                files["sunrise-mod.toml"] = text.encode()
            _, core_crates = collect_crate_closure(repo, core, workspace_defaults, manifests_only=True)
            core_helpers = set(core_crates) - {core.crate_dir}
        source_files, cargo = as_modules(source_files, core_helpers)
        if cargo["package"]["version"] != manifest["version"]:
            raise ValueError(f"{spec.mod_id}: root Cargo version differs from mod version")
        if cargo["dependencies"].get("sunrise-mod-api") != {"path": SDK_API_PATH}:
            raise ValueError(f"{spec.mod_id}: expected a root SDK dependency")
        source_files["Cargo.toml"] = "".join(
            f"[{section}]\n"
            + "".join(f"{_toml_key(k)} = {_toml_value(v)}\n" for k, v in entries.items())
            + "\n"
            for section, entries in cargo.items()
        ).encode()
        crates = [spec.crate_dir]
    for rel, raw in source_files.items():
        _check_binary_header(rel, raw)
        files[rel] = raw

    content_files: dict[str, bytes] = {}
    if carried_root is not None:
        carried_mod = carried_root / spec.carry_dir
        if carried_mod.is_dir():
            _collect_content_tree(
                carried_mod,
                content_files,
                mod_id=spec.mod_id,
                extra_namespaces=extra_namespaces,
            )
    # Crate-authored assets/data (e.g. data/<ns>/sunrise/menu/*.json) overlay carried resources.
    _collect_content_tree(
        crate_root,
        content_files,
        mod_id=spec.mod_id,
        extra_namespaces=extra_namespaces,
    )
    files.update(content_files)

    # Check case-insensitive uniqueness across all entries (Windows/macOS portability rule).
    seen_lower: dict[str, str] = {}
    for rel in sorted(files):
        if rel == "page.toml" or rel.startswith("page/"):
            raise ValueError(f"{rel}: registry page entries must not be packed in .smod")
        low = rel.lower()
        if low in seen_lower:
            raise ValueError(f"case-insensitive path collision: {seen_lower[low]!r} vs {rel!r}")
        seen_lower[low] = rel

    smod_path = out_dir / f"{spec.mod_id}.smod"
    hasher = hashlib.sha256()
    if dry_run:
        # Compute deterministic in-memory zip digest without touching disk.
        import io

        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
            for rel in sorted(files):
                info = zipfile.ZipInfo(rel, date_time=ZIP_FIXED_DATE)
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = ZIP_FILE_MODE
                zf.writestr(info, files[rel])
        payload = buf.getvalue()
        hasher.update(payload)
        size = len(payload)
    else:
        out_dir.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(smod_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
            for rel in sorted(files):
                info = zipfile.ZipInfo(rel, date_time=ZIP_FIXED_DATE)
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = ZIP_FILE_MODE
                zf.writestr(info, files[rel])
        payload = smod_path.read_bytes()
        hasher.update(payload)
        size = len(payload)

    asset_count = sum(1 for k in files if k.startswith("assets/"))
    data_count = sum(1 for k in files if k.startswith("data/"))
    return {
        "id": spec.mod_id,
        "version": str(manifest["version"]),
        "path": str(smod_path),
        "size": size,
        "sha256": hasher.hexdigest(),
        "crates": len(crates),
        "source_files": len(source_files),
        "asset_files": asset_count,
        "data_files": data_count,
        "total_files": len(files),
    }


def parse_module_list(raw: str) -> list[ModuleSpec]:
    if raw.strip().lower() == "all":
        return list(MODULES.values())
    selected: list[ModuleSpec] = []
    seen: set[str] = set()
    for token in re.split(r"[,\s]+", raw.strip()):
        if not token:
            continue
        if token not in MODULES:
            valid = ", ".join(MODULES)
            raise ValueError(f"unknown module {token!r} (expected 'all' or subset of: {valid})")
        if token not in seen:
            seen.add(token)
            selected.append(MODULES[token])
    if not selected:
        raise ValueError("no modules selected")
    return selected


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument(
        "--modules",
        default="all",
        help="comma-separated mod IDs or 'all' (default: all)",
    )
    ap.add_argument(
        "--carried",
        type=Path,
        default=None,
        help="carried resources root produced by tools/carry_over.py (omit to pack crate-authored data only)",
    )
    ap.add_argument(
        "--out",
        type=Path,
        default=REPO / "target" / "smod",
        help="output directory for generated .smod files (default: target/smod)",
    )
    ap.add_argument(
        "--sunrise-commit",
        default=None,
        help="optional 40-char lowercase hex commit override for [native] sunrise",
    )
    ap.add_argument(
        "--sdk-modules", action="store_true",
        help="compile helpers as modules of their owning SDK root and pin addons to that core",
    )
    ap.add_argument("--dry-run", action="store_true", help="validate and hash without writing files")
    ap.add_argument("--json", action="store_true", help="print summary as JSON")
    args = ap.parse_args(argv)

    specs = parse_module_list(args.modules)
    carried = args.carried.resolve() if args.carried is not None else None
    if carried is not None and not carried.is_dir():
        print(f"error: --carried directory does not exist: {carried}", file=sys.stderr)
        return 2

    results = [
        package_module(
            REPO,
            spec,
            carried_root=carried,
            out_dir=args.out.resolve(),
            sunrise_commit=args.sunrise_commit,
            dry_run=args.dry_run,
            sdk_modules=args.sdk_modules,
        )
        for spec in specs
    ]

    if args.json:
        print(json.dumps(results, indent=2))
    else:
        for r in results:
            print(
                f"{r['id']} {r['version']} -> {r['path']} "
                f"({r['size']:,} bytes, {r['crates']} crates, "
                f"{r['source_files']} src, {r['asset_files']} assets, {r['data_files']} data, "
                f"sha256={r['sha256'][:12]})"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
