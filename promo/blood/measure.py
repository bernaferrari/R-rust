"""Collect paired CLI CPU and wall times and check the exact printed results."""

import argparse
import json
from pathlib import Path
import platform
from resource import RUSAGE_CHILDREN, getrusage
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "blood"
RUNS = 11
WARMUPS = 2
DATA = r'cat(mtcars$wt, "\n"); cat(mtcars$mpg, "\n")'
FIT = r'fit <- lm(mpg ~ wt, mtcars); cat(round(coef(fit), 4), "\n")'
CASES = ["cat(1)", FIT, "for (i in 1:1000) " + FIT]


def output(*args):
    return subprocess.check_output(args, cwd=WORK, text=True).strip()


def cpu():
    usage = getrusage(RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def run(command, code):
    start_cpu = cpu()
    start = time.perf_counter()
    p = subprocess.run(
        [*command, "-e", code], cwd=WORK, capture_output=True, check=True
    )
    elapsed = time.perf_counter() - start
    used = cpu() - start_cpu
    if p.stderr:
        raise RuntimeError(p.stderr)
    return p.stdout, dict(
        cpu_ms=round(1000 * used, 3), wall_ms=round(1000 * elapsed, 3)
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("rblood", type=Path)
    parser.add_argument("rscript")
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    commands = {
        "Blood": [str(args.rblood.resolve())],
        "GNU R": [args.rscript, "--vanilla"],
    }
    result = dict(
        blood_tree=output("git", "rev-parse", "HEAD:blood"),
        blood=output("blood", "--version"),
        reference=output(args.rscript, "--version"),
        cpu=output("sysctl", "-n", "machdep.cpu.brand_string"),
        macos=platform.mac_ver()[0],
        warmups=WARMUPS,
        runs=RUNS,
        cases=[],
    )
    points = [run(cmd, DATA)[0] for cmd in commands.values()]
    if points[0] != points[1]:
        raise ValueError(points)
    result["data"] = points[0].decode()
    for code in CASES:
        records = {name: [] for name in commands}
        expected = None
        for i in range(-WARMUPS, RUNS):
            order = list(commands)
            if i % 2:
                order.reverse()
            for name in order:
                value, timing = run(commands[name], code)
                if expected is None:
                    expected = value
                if value != expected:
                    raise ValueError((name, code, value, expected))
                if i >= 0:
                    records[name].append(timing)
        result["cases"].append(
            dict(code=code, stdout=expected.decode(), samples=records)
        )
        print(code, expected, flush=True)
    args.destination.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
