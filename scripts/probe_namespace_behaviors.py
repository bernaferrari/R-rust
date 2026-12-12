#!/usr/bin/env python3
"""Run reviewed behavior fixtures in fresh GNU, native and optimized Wasm sessions."""
from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from join_gnu_r_api_evidence import digest, read_json, require, write_table
from optimize_wasm_runtime import VERSION
from validate_r_oracle import DEFAULT_MANIFEST, load_manifest, verify_runtime

SCRIPTS = Path(__file__).resolve().parent
FIXTURES = SCRIPTS.parent / "tests" / "namespace-behaviors"
# Source-controlled primary attribution only. No filenames, R code, commands
# or expressions are generated from a supplied census or artifact manifest.
CASES = {
    "match-missing.R": ("base", "match", "First numeric match with NA, NaN, signed zero and a miss"),
    "rep-named.R": ("base", "rep", "Named integers with each and truncated length.out"),
    "vapply-shape.R": ("base", "vapply", "Two named integer results per named input"),
    "pmin-nan.R": ("base", "pmin", "Mixed NA and NaN with both na.rm settings"),
    "rowSums-dimnames.R": ("base", "rowSums", "Named matrix with both na.rm settings"),
    "split-levels.R": ("base", "split", "Unused factor levels and a missing group"),
    "tryCatch-finally.R": ("base", "tryCatch", "Error handler return and finally ordering"),
    "substitute-promise.R": ("base", "substitute", "Repeated formal with an unforced promise"),
    "as.Date-factor.R": ("base", "as.Date", "Factor labels with leap day and missing value"),
    "readBin-endian.R": ("base", "readBin", "Signed 16-bit integers from a big-endian raw vector"),
}
COLUMNS = [
    "package", "name", "fixture", "scope", "target", "status", "source_sha256",
    "stdout_sha256", "stderr_sha256", "exit_code", "stdout_path", "stderr_path",
]


def check_optimized(wasm: Path) -> None:
    receipt = read_json(wasm / "rust-runtime-optimization.json")
    binary = wasm / "r_wasm_bg.wasm"
    require(receipt.get("schema_version") == 1 and receipt.get("binaryen_version") == VERSION
            and receipt.get("arguments") == ["-Oz"], "expected pinned Binaryen -Oz receipt")
    expected = {"bytes": binary.stat().st_size, "sha256": digest(binary)}
    require(receipt.get("output") == expected, "optimized Wasm receipt does not match binary")


def execute(command: list, script: Path) -> tuple[int, bytes, bytes]:
    with tempfile.TemporaryDirectory() as folder:
        env = dict(PATH=os.defpath, HOME=folder, TMPDIR=folder, LC_ALL="C", TZ="UTC")
        try:
            result = subprocess.run([*command, script], cwd=folder, env=env,
                                    capture_output=True, timeout=60)
            return result.returncode, result.stdout, result.stderr
        except subprocess.TimeoutExpired as exc:
            return 124, exc.stdout or b"", (exc.stderr or b"") + b"probe timed out\n"


def classify(target, result, reference):
    code, out, err = result
    if code or not out.strip() or err:
        return "error"
    if target == "gnu":
        return "oracle"
    if classify("gnu", reference, None) != "oracle":
        return "unavailable"
    return "verified" if result == reference else "mismatch"


def run(args):
    output = args.output.absolute()
    require(not output.is_symlink() and (not output.exists() or
            (output.is_dir() and not any(output.iterdir()))), "output must be new or empty")
    manifest = load_manifest(DEFAULT_MANIFEST)
    commit = manifest["source"]["commit"]
    oracle = (args.runtime or Path.home() / ".cache/rport/r-oracle" / commit / "bin/Rscript").resolve()
    runner = args.runner.resolve()
    wasm = args.wasm_dir.resolve()
    adapter = SCRIPTS / "probe_namespace_bindings.mjs"
    node = shutil.which("node")
    require(node is not None, "Node.js is required")
    node = Path(node).resolve()
    commands = {"gnu": [oracle, "--vanilla"], "native": [runner], "wasm": [node, adapter, wasm]}
    artifacts = {
        "oracle_manifest": DEFAULT_MANIFEST, "oracle": oracle, "native": runner, "node": node,
        "adapter": adapter, "probe": Path(__file__), "wasm": wasm / "r_wasm_bg.wasm",
        "glue": wasm / "r_wasm.js", "optimization": wasm / "rust-runtime-optimization.json",
        **{name: FIXTURES / name for name in CASES},
    }
    hashes = {key: digest(path) for key, path in artifacts.items()}
    verify_runtime(manifest, DEFAULT_MANIFEST, str(oracle))
    check_optimized(wasm)
    rows = []
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as folder:
        stage = Path(folder) / "results"
        stage.mkdir()
        for filename, (package, name, scope) in CASES.items():
            fixture = FIXTURES / filename
            results = {target: execute(cmd, fixture) for target, cmd in commands.items()}
            for target, result in results.items():
                code, out, err = result
                status = classify(target, result, results["gnu"])
                stdout = stage / f"{filename}.{target}.stdout"
                stderr = stage / f"{filename}.{target}.stderr"
                stdout.write_bytes(out)
                stderr.write_bytes(err)
                rows.append(dict(package=package, name=name, fixture=f"tests/namespace-behaviors/{filename}",
                                 scope=scope, target=target, status=status, exit_code=str(code),
                                 source_sha256=hashes[filename], stdout_path=stdout.name,
                                 stdout_sha256=digest(stdout), stderr_path=stderr.name,
                                 stderr_sha256=digest(stderr)))
        require(hashes == {k: digest(v) for k, v in artifacts.items()}, "artifact changed during probe")
        table = stage / "behaviors.csv"
        write_table(table, COLUMNS, rows)
        counts = {t: Counter(r["status"] for r in rows if r["target"] == t) for t in commands}
        summary = {
            "schema_version": 1, "oracle_source_commit": commit, "artifact_sha256": hashes,
            "behaviors_sha256": digest(table), "status_counts": counts,
            "profiles": {"gnu": "Rscript --vanilla", "native": "provided native runner",
                         "wasm": "Node WasmRSession.eval_interactive, Binaryen -Oz"},
            "scope": "Only the specified behavior of the primary binding in each reviewed fixture.",
            "unlisted_behaviors": "untested", "full_gnu_r_parity": False,
        }
        (stage / "behavior-evidence.json").write_text(
            json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        stage.rename(output)
    print(json.dumps(counts, sort_keys=True))
    return 0 if all(row["status"] in ("oracle", "verified") for row in rows) else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", type=Path, required=True)
    parser.add_argument("--wasm-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--runtime", type=Path, help="installed pinned Rscript")
    try:
        sys.exit(run(parser.parse_args()))
    except (OSError, ValueError) as exc:
        sys.exit(str(exc))
