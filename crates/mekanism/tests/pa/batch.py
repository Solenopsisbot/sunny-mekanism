"""Run live PA cases. Put DEVRUN CTL RESOURCES before --cases NAME ... ."""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from run import ISOLATED_ENV_KEYS
from runner_source import FIXTURE, MODS, ROOT, discover

RUNNER = FIXTURE / "run.py"
VERSION = 1
FIRST = (
    "multiplayer-windows", "e3d-fuelwood_heater", "e1-enrichment_chamber",
    "e16-qio_dashboard", "e4-basic_smelting_factory", "multiplayer-portable-qio",
    "multiplayer-lifecycle",
)
GATES = ("server_marker", "client_marker", "disk_rows_ok", "second_process_reopen_ok")


def fingerprint(args):
    """Include the runner, executable inputs and files staged outside the binary."""
    roots = [*args.paths, args.carried, FIXTURE]
    for crate, _ in MODS.values():
        source = ROOT / "crates" / crate
        roots.extend(source / item for item in ("Cargo.toml", "sunrise-mod.toml", "src",
                                                 "assets", "data") if (source / item).exists())
    digest = hashlib.sha256()
    for root in roots:
        digest.update(os.fsencode(root) + b"\0")
        for path in sorted(root.rglob("*")) if root.is_dir() else [root]:
            if "__pycache__" in path.parts or not path.is_file():
                continue
            digest.update(os.fsencode(path.relative_to(root)) + b"\0")
            with path.open("rb") as stream:
                digest.update(hashlib.file_digest(stream, "sha256").digest())
    return digest.hexdigest()


def execute(args, name):
    log = args.output / f"{name}.log"
    command = [sys.executable, "-B", RUNNER, "--case", name, "--carried", args.carried,
               "--artifacts", args.artifacts, *args.paths]
    with log.open("w") as out:
        try:
            with tempfile.TemporaryDirectory(prefix="pa-batch-") as tmp:
                env = os.environ.copy()
                for key in (*ISOLATED_ENV_KEYS, "HOME", "TMPDIR", "XDG_CACHE_HOME"):
                    env[key] = tempfile.mkdtemp(dir=tmp)
                env.update(SUNRISE_NO_AUDIO="1", SUNRISE_LAUNCHER_NO_SELF_UPDATE="1")
                code = subprocess.run(command, cwd=tmp, env=env, stdin=subprocess.DEVNULL,
                                      stdout=out, stderr=subprocess.STDOUT).returncode
        except OSError as exc:
            print(exc, file=out)
            code = None
    # run.py exits successfully only after both marker pairs and save inspection.
    return dict(case_name=name, attempted=code is not None, returncode=code, log=log.name,
                failure_reason=None if code == 0 else f"run.py exit {code}, see {log.name}",
                **dict.fromkeys(GATES, code == 0))


def passed(row):
    return (row.get("attempted") is True and row.get("returncode") == 0
            and not row.get("failure_reason") and not row.get("blocker")
            and all(row.get(key) is True for key in GATES))


def main(argv=None):
    cases = discover()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs=3, type=Path, metavar="PATH")
    parser.add_argument("--carried", type=Path, default=ROOT / "mods")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path)
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--resume", action="store_true", help="reuse matching passes only")
    parser.add_argument("--cases", nargs="+", choices=cases)
    args = parser.parse_args(argv)
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    args.paths = [p.resolve() for p in args.paths]
    args.carried = args.carried.resolve()
    args.artifacts = (args.artifacts or args.output / "artifacts").resolve()
    binary, ctl, resources = args.paths
    if not (binary.is_file() and ctl.is_file() and resources.is_dir() and args.carried.is_dir()):
        parser.error("expected devrun and ctl files, prepared resources and carried directories")
    selected = set(args.cases or cases)
    order = [n for n in dict.fromkeys((*FIRST, *cases)) if n in selected]
    args.output.mkdir(parents=True, exist_ok=True)
    evidence = args.output / "evidence.json"
    identity = {"version": VERSION, "digest": fingerprint(args)}
    rows = {}
    if args.resume and evidence.exists():
        previous = json.loads(evidence.read_text())
        if any(previous.get(k) != v for k, v in identity.items()):
            parser.error("stale evidence: version or inputs changed. Use a fresh output directory")
        rows = {r["case_name"]: r for r in previous["cases"]}
    pending = [n for n in order if not passed(rows.get(n, {}))]

    def checkpoint():
        data = {**identity, "cases": list(rows.values())}
        temp = evidence.with_suffix(".tmp")
        temp.write_text(json.dumps(data, indent=2) + "\n")
        temp.replace(evidence)

    checkpoint()
    pool = ThreadPoolExecutor(args.jobs)
    try:
        for future in as_completed([pool.submit(execute, args, n) for n in pending]):
            row = future.result()
            name = row["case_name"]
            rows[name] = row
            checkpoint()
            print(name, row["failure_reason"] or "passed", flush=True)
    finally:
        pool.shutdown(cancel_futures=True)
    return int(any(not passed(rows[n]) for n in order))


if __name__ == "__main__":
    sys.exit(main())
