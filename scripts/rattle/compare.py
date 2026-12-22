"""Compare two builds of bench.rs in the same Linux environment."""

import argparse
from statistics import median
import subprocess
from time import perf_counter

ROUNDS = {"ansari": 200, "splines": 500, "stl": 50, "deflate": 800}
TRIALS = 12


def compare(case, rounds, commands):
    def run(compiler, count):
        start = perf_counter()
        output = subprocess.check_output([*commands[compiler], case, str(count)])
        return output, (perf_counter() - start) * 1000

    # One pass prints every result bit pattern, followed by the checksum.
    reference, _ = run("rust", 1)
    if len(reference.splitlines()) < 2 or reference != run("rattle", 1)[0]:
        raise SystemExit(f"{case} failed the full output comparison")

    # Warm up both binaries, then check every timed batch against Rust.
    expected, _ = run("rust", rounds)
    if not expected.strip() or expected != run("rattle", rounds)[0]:
        raise SystemExit(f"{case} failed the warm-up comparison")
    times = {name: [] for name in commands}
    for trial in range(TRIALS):
        for name in reversed(commands) if trial % 2 else commands:
            output, ms = run(name, rounds)
            if output != expected:
                raise SystemExit(f"{case} failed in {name} trial {trial + 1}")
            times[name].append(ms)
    rust = median(times["rust"])
    rattle = median(times["rattle"])
    print(f"{case} ({rounds} rounds), checksum {expected.decode().strip()}")
    for name, samples in times.items():
        print(f"  {name} ms", " ".join(f"{ms:.2f}" for ms in samples))
    print(f"  medians {rust:.2f} vs {rattle:.2f} ms, Rattle/Rust {rattle/rust:.3f}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust")
    parser.add_argument("rattle")
    parser.add_argument("--runner", help="Optional translator used for both binaries")
    args = parser.parse_args()
    prefix = [args.runner] if args.runner else []
    binaries = {"rust": prefix + [args.rust], "rattle": prefix + [args.rattle]}
    for workload, count in ROUNDS.items():
        compare(workload, count, binaries)
