#!/usr/bin/env python3
"""Emit early, post-expansion static declarations for Android workspace libraries."""

import os
import sys


def main():
    compiler, *args = sys.argv[1:]
    # Cargo also probes rustc and builds proc macros and build scripts for
    # the host. Only the Android code generation units are audited here.
    target = args[args.index("--target") + 1] if "--target" in args else ""
    if target.endswith("-android") and any(arg.startswith("--emit=") for arg in args):
        args.append("--emit=mir")
    os.execvp(compiler, [compiler, *args])


if __name__ == "__main__":
    main()
