#!/usr/bin/env python3
"""Compare native workload clocks and pinned GNU R sampling on Linux or macOS."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time

from validate_r_oracle import load_manifest, verify_runtime

SCRIPTS = Path(__file__).resolve().parent
MANIFEST = SCRIPTS.parent / "oracle/r-oracle.json"


def execute(command, script):
    with TemporaryDirectory(prefix="rport-profile-") as folder:
        env = dict(PATH=os.defpath, HOME=folder, TMPDIR=folder, LC_ALL="C", TZ="UTC")
        return subprocess.run(
            [*command, SCRIPTS / script], check=True, text=True, cwd=folder,
            env=env, stdout=subprocess.PIPE, timeout=120,
        ).stdout.splitlines()


def workload(command):
    header, *lines = execute(command, "profile_workloads.R")
    if header.split() not in (["Rprof", "1"], ["Rprof", "0"]):
        raise ValueError(header)
    clocks = {"Rprof": header.split()[1] == "1"}
    for line in lines:
        kind, start, end, cpu, thread, elapsed, child, value = line.split()
        clocks[kind] = dict(
            start=float(start), end=float(end), process_cpu=float(cpu),
            thread_cpu=None if thread == "NA" else float(thread),
            elapsed=float(elapsed), child_cpu=float(child), value=float(value),
        )
    return clocks


def parallel(command):
    # Each child owns its own interpreter. Never pass an R object between
    # workers or inspect a running evaluator from a second thread.
    with ThreadPoolExecutor(max_workers=2) as pool:
        start = time.monotonic()
        thread = time.thread_time()
        cpu = time.process_time()
        workers = list(pool.map(workload, [command, command]))
        process_cpu = time.process_time() - cpu
        thread_cpu = time.thread_time() - thread
        elapsed = time.monotonic() - start
    products = [worker["matmul"] for worker in workers]
    overlap = min(row["end"] for row in products) - max(row["start"] for row in products)
    return dict(
        coordinator_thread_cpu=thread_cpu, coordinator_process_cpu=process_cpu,
        elapsed=elapsed, matmul_overlap=max(0, overlap), workers=workers,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native_runner", type=Path)
    parser.add_argument("--rscript", type=Path)
    args = parser.parse_args()
    manifest = load_manifest(MANIFEST)
    commit = manifest["source"]["commit"]
    oracle = args.rscript or Path.home() / ".cache/rport/r-oracle" / commit / "bin/Rscript"
    verify_runtime(manifest, MANIFEST, str(oracle))
    gnu = [oracle.absolute(), "--vanilla"]
    header, *rows = execute(gnu, "profile_oracle.R")
    report = {
        "oracle_commit": commit,
        "gnu_samples": [dict(zip(header.split(), line.split(), strict=True)) for line in rows],
    }
    for engine, command in (("gnu", gnu), ("rport", [args.native_runner.resolve()])):
        single = workload(command)
        pair = parallel(command)
        report[engine] = {"single": single, "parallel": pair}
        for worker in [single, *pair["workers"]]:
            if worker["matmul"]["value"] != report["gnu"]["single"]["matmul"]["value"]:
                raise ValueError(f"{engine} matrix product differs at 12 significant digits")
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
