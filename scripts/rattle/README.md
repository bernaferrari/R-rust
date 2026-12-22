# Rattle experiment

Keep Rust for the interpreter. Four workloads compiled unchanged in Rattle's Rust
dialect. Only the hash-map-heavy Ansari–Bradley calculation was clearly faster
in this environment. The full CLI did not build, so there is no end-to-end
interpreter measurement.

## Results

Median elapsed milliseconds per batch, including process startup, input generation,
allocation and checksum. Lower is better. [Raw timings](results.txt) come from
the repeat run with the included build script on rport revision `86ddc1516`.

| Workload | Calls per batch | Rust | Rattle | Rattle / Rust |
| --- | ---: | ---: | ---: | ---: |
| Ansari–Bradley CDF, m = n = 20 | 200 | 316.80 | 109.07 | 0.344 |
| Natural cubic spline, 1,024 knots and 16,384 queries | 500 | 304.15 | 328.43 | 1.080 |
| Seasonal-trend decomposition (STL), 2,400 observations | 50 | 287.79 | 362.94 | 1.261 |
| Level 6 zlib compression, 64 KiB synthetic input | 800 | 312.83 | 325.70 | 1.041 |

The first three workloads use complete modules from `crates/r-stats/src`.
The last uses the complete `vendor/zlib-bitexact-rs` library. Each pair passed
a byte comparison of the first call's output (all floating-point bit patterns
or encoded bytes), then a warm-up and 12 trials in alternating order. Every
batch checksum matched. These checks cover the selected inputs only.

Both x86-64 executables ran under **Rosetta** in the same Ubuntu 24.04 ARM64
Lima VM (4 CPUs, 8 GiB, Apple M2 Max). QEMU user mode ran the Rattle compiler
because it crashed under Rosetta. Compilation was outside the timings. Translation,
allocators and standard libraries can all affect the result. In particular,
`pansari` uses each language's default `HashMap`. Repeat on native x86-64 Linux
before making a performance decision.

## What prevented a full build

- Directly passing `crates/r-host-cli/src/main.rs` to Rattle with its standard
  libraries left `anyhow` and `r_runtime` unresolved. Rattle needs an explicit
  crate graph. This error alone says nothing about either dependency's compatibility.
- The [preview's limitations](https://github.com/anthropics/rattle/blob/3237c1496/rattle/docs/GUIDE.md#what-is-missing)
  include build scripts, procedural macros and `include_bytes!`. These affect
  `crates/r-base/build.rs`, the generated assets in `crates/r-base/src/assets.rs`
  and dependencies such as `serde_derive`. They would need replacements or
  preprocessing outside Rattle.
- A separate probe of `crates/r-math/src/lib.rs` reported four missing `libm`
  references and six unsupported unsized type arguments in the Bessel I/K
  modules, including the slice at `special/bessel_i.rs:449`. Direct probes of
  the locked dependency sources also failed on `libm` macro constants and
  `smallvec` union syntax. These were source probes without Cargo's feature
  processing. Some rejected code is behind feature gates.

## Reproduce on x86-64 Linux with AVX2

Use Python 3.8+, Bash, rustc 1.99.1 with the `x86_64-unknown-linux-musl`
standard library and a Rattle installation with `bin/rattle` and `lib/*.rti`.
This run used the [unofficial rattleup archive](https://github.com/mikamika06/rattleup/releases/tag/rattle-3237c1496)
for upstream `3237c1496bb7566637d2bacf51c67d8c984d4e56`. The downloaded
`rattle-x86_64-linux.tar.zst` matched SHA-256
`71fce15c5c67b74e81a5236d9e5d1a3018adb6ad7244cd82bafa6cd810b3d78f`.
Use a disposable environment. [Rattle's unproved builds](https://github.com/anthropics/rattle/blob/3237c1496/rattle/README.md#building-without-proofs)
skip proof checking and provide no safety guarantees.

Run from the repository root with `RATTLE_HOME` pointing to the unpacked toolchain.

```sh
out=$(mktemp -d)
scripts/rattle/build.sh rust "$out"
scripts/rattle/build.sh rattle "$out"
python3 scripts/rattle/compare.py "$out/rust-bench" "$out/rattle-bench"
```

Rust uses optimization level 3, x86-64-v3 and abort on panic. Rattle uses
`-O3 --unproved`. To reproduce the translated setup, cross-build Rust on the
Mac with `MUSL_SYSROOT` set to a matching standalone target sysroot, copy
`rust-bench` into the VM, set `RATTLE_RUNNER=qemu-x86_64` for the Rattle
build there, then pass `--runner /mnt/lima-rosetta/rosetta` to the comparison.
