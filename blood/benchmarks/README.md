# Reproduce the linear model benchmark

Run from the Blood package directory on macOS. The recorded run used
Blood 0.0.25 in release mode and GNU R 4.6.2 with `--vanilla`. The harness
needs Python 3, Git and an Rscript executable.

```sh
blood build --release -o ./rblood
python3 benchmarks/measure.py ./rblood "$(command -v Rscript)" /tmp/rblood-results.json
```

Before timing, the harness compares the two input columns from all 32 rows
of `mtcars`. For each workload it alternates which interpreter starts first,
discards two warmup pairs and records 11 pairs. It stops on a failed exit,
any stderr or a difference in stdout. The regression workloads print the
final coefficients rounded to four decimal places.

[results.json](results.json) records each process's user plus system CPU
time and wall time in milliseconds. The table in the [README](../README.md)
uses median CPU time. Startup, evaluation, printing and exit are included.
The CLIs initialize different environments, so the first workload is useful
for interpreting the cost of a single fit.

The recorded [source snapshot](https://github.com/bernaferrari/R-rust/tree/9c3836b9759d084a68bc3046b35e8b1a81d0a55d/blood)
is identified by its Git tree in the results file.
