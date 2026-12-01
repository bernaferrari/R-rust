#!/usr/bin/env python3
"""Measure rport baseenv ownership against GNU R package ownership.

The rehoming burn-down needs one precise inventory, not anecdotal fragment
names. This probe asks both implementations for their actual baseenv frames,
then asks GNU for the complete namespace/export surface of the baked packages.
Every extra rport baseenv name is classified by GNU ownership so the rehoming
sequence can measure exactly how many incorrectly flat bindings remain.
"""
from __future__ import annotations

import argparse
import csv
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
GNU = Path(os.environ.get("GNU_RSCRIPT", "/opt/homebrew/opt/r/bin/Rscript"))
CLI = ROOT / "target/debug/r-host-cli"
PACKAGES = ["stats", "utils", "graphics", "grDevices", "methods"]


def run(command: list[str], *, input_text: str | None = None, cwd: Path = ROOT) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        input=input_text,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        cwd=cwd,
        check=False,
    )


def require_ok(result: subprocess.CompletedProcess[str], what: str) -> None:
    if result.returncode != 0:
        raise SystemExit(f"{what} exited {result.returncode}:\n{result.stdout}{result.stderr}")


def lines(path: Path) -> list[str]:
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, help="directory receiving CSV/TSV inventory files")
    parser.add_argument("--print-names", action="store_true", help="print every extra name after the summary")
    args = parser.parse_args()

    if not GNU.exists():
        raise SystemExit(f"GNU Rscript not found at {GNU}")
    if not CLI.exists():
        build = run(["scripts/cargo_dev.sh", "build", "-p", "r-host-cli"])
        require_ok(build, "r-host-cli build")

    out = args.out or Path(tempfile.mkdtemp(prefix="rport-base-ownership-"))
    out.mkdir(parents=True, exist_ok=True)
    rport_base = out / "rport-base.txt"
    rport_prims = out / "rport-base-primitives.tsv"
    gnu_base = out / "gnu-base.txt"

    # Rport's CLI echoes prompts on stdout, but the writeLines side effects are
    # exact and avoid depending on renderer details.
    probe = "\n".join([
        f'writeLines(sort(ls(baseenv(), all.names=TRUE)), "{rport_base}")',
        'n <- sort(ls(baseenv(), all.names=TRUE))',
        'p <- vapply(n, function(x) is.primitive(get(x, envir=baseenv(), inherits=FALSE)), logical(1L))',
        f'writeLines(paste(n, ifelse(p, "TRUE", "FALSE"), sep="\\t"), "{rport_prims}")',
        "q()",
        "",
    ])
    result = run([str(CLI)], input_text=probe)
    require_ok(result, "rport baseenv probe")
    if not rport_base.exists():
        raise SystemExit(f"rport probe did not write {rport_base}:\n{result.stdout}{result.stderr}")

    gnu_script = out / "gnu-probe.R"
    gnu_script.write_text(
        f"writeLines(sort(ls(baseenv(), all.names=TRUE)), {str(gnu_base)!r})\n"
        + "".join(
            f"writeLines(sort(ls(asNamespace('{p}'), all.names=TRUE)), {str(out / f'gnu-{p}-all.txt')!r})\n"
            f"writeLines(sort(getNamespaceExports('{p}')), {str(out / f'gnu-{p}-exports.txt')!r})\n"
            for p in PACKAGES
        ),
        encoding="utf-8",
    )
    result = run([str(GNU), "--vanilla", str(gnu_script)])
    require_ok(result, "GNU namespace probe")

    rport_names = set(lines(rport_base))
    gnu_names = set(lines(gnu_base))
    primitive = {}
    for row in lines(rport_prims):
        name, flag = row.rsplit("\t", 1)
        primitive[name] = flag == "TRUE"

    namespace_all: dict[str, set[str]] = {}
    namespace_exports: dict[str, set[str]] = {}
    for package in PACKAGES:
        namespace_all[package] = set(lines(out / f"gnu-{package}-all.txt"))
        namespace_exports[package] = set(lines(out / f"gnu-{package}-exports.txt"))

    extra = sorted(rport_names - gnu_names)
    missing = sorted(gnu_names - rport_names)
    rows = []
    counts = {package: 0 for package in PACKAGES} | {"unowned": 0}
    export_counts = {package: 0 for package in PACKAGES}
    for name in extra:
        owner = "unowned"
        # Exports decide ownership before internal namespace membership. The
        # package order is significant only for duplicate internal helper names.
        exported = False
        for package in PACKAGES:
            if name in namespace_exports[package]:
                owner = package
                exported = True
                break
        if owner == "unowned":
            for package in PACKAGES:
                if name in namespace_all[package]:
                    owner = package
                    break
        counts[owner] += 1
        if exported:
            export_counts[owner] += 1
        rows.append({
            "name": name,
            "rport_primitive": "true" if primitive.get(name, False) else "false",
            "gnu_owner": owner,
            "gnu_exported": "true" if exported else "false",
        })

    inventory = out / "extra-in-base.csv"
    with inventory.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=["name", "rport_primitive", "gnu_owner", "gnu_exported"])
        writer.writeheader()
        writer.writerows(rows)
    (out / "missing-in-base.txt").write_text("\n".join(missing) + ("\n" if missing else ""), encoding="utf-8")

    print(f"rport-base={len(rport_names)} gnu-base={len(gnu_names)} shared={len(rport_names & gnu_names)}")
    print(f"extra-in-base={len(extra)} missing-from-rport-base={len(missing)} inventory={inventory}")
    for package in PACKAGES:
        print(f"extra-owner-{package}={counts[package]} exported={export_counts[package]}")
    print(f"extra-owner-unowned={counts['unowned']}")
    primitive_extra = sum(row["rport_primitive"] == "true" for row in rows)
    print(f"extra-primitive={primitive_extra} extra-nonprimitive={len(extra) - primitive_extra}")
    if args.print_names:
        for row in rows:
            print(f"{row['name']}\t{row['gnu_owner']}\t{row['gnu_exported']}\t{row['rport_primitive']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
