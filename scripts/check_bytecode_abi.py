#!/usr/bin/env python3
"""Check decoded GNU instruction numbers, operand counts and version bounds."""

import argparse
import json
from pathlib import Path
import re
import subprocess


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "oracle/r-oracle.json"
RUST = ROOT / "crates/r-core/src"


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--r-source", type=Path, default=ROOT / "r-source",
                        help="GNU R git clone containing the pinned commit")
    args = parser.parse_args()
    revision = json.loads(MANIFEST.read_text())["source"]["commit"]

    def pinned(path):
        result = subprocess.run(
            ["git", "-C", str(args.r_source), "show", f"{revision}:{path}"],
            capture_output=True, text=True, encoding="utf-8",
        )
        require(result.returncode == 0, f"Cannot read {revision}:{path} in {args.r_source}")
        return result.stdout

    evaluator = pinned("src/main/eval.c")
    compiler = pinned("src/library/compiler/R/cmp.R")
    decoder = (RUST / "gnuser.rs").read_text()
    for c_name, rust_name in [("R_bcMinVersion", "GNU_BC_MIN_VERSION"),
                              ("R_bcVersion", "GNU_BC_VERSION")]:
        original = re.search(rf"static int {c_name}\s*=\s*(\d+);", evaluator)
        port = re.search(rf"pub const {rust_name}: i32 = (\d+);", decoder)
        require(original and port and original[1] == port[1], f"{rust_name} differs from {c_name}")

    enum = evaluator.split("BCMISMATCH_OP,", 1)
    require(len(enum) == 2 and "OPCOUNT" in enum[1], "Cannot locate GNU opcode enum")
    names = ["BCMISMATCH"] + re.findall(
        r"^\s*(\w+)_OP\s*,", enum[1].split("OPCOUNT", 1)[0], re.M
    )
    ops = re.findall(r"^\s*OP\((\w+),\s*(\d+)\)", evaluator, re.M)
    argc = re.findall(r"^(\w+)\.OP\s*=\s*(\d+)", compiler, re.M)
    indices = re.findall(r"^(\w+)\.OP\s*<-\s*(\d+)", compiler, re.M)
    table = (RUST / "gnuser/bytecode.rs").read_text()
    body = re.search(r"const WIDTHS: \[u8; 129\] = \[\n(.*?)\n\];", table, re.S)
    require(body, "Cannot locate Rust WIDTHS")
    rows = body[1].splitlines()
    for label, items in [("GNU enum", names), ("eval.c", ops), ("cmp.R widths", argc),
                         ("cmp.R numbers", indices), ("Rust WIDTHS", rows)]:
        require(len(items) == 129, f"{label} has {len(items)} entries, expected 129")
    for i, row in enumerate(rows):
        entry = re.fullmatch(r"\s*(\d+),\s*// (\d+) (\w+)", row)
        require(entry, f"Cannot parse WIDTHS[{i}]")
        width, number, name = entry.groups()
        require(number == str(i) and name == names[i] and (name, number) == indices[i],
                f"Opcode {i} disagrees with the GNU enum or cmp.R assignment: {row}")
        require(ops[i] == argc[i] == (name, width),
                f"Opcode {i} disagrees with eval.c or cmp.R widths: {row}")
    print(f"Verified all 129 opcodes and both bytecode version bounds against {revision}")


if __name__ == "__main__":
    main()
