# Android global declaration inventory

Run `scripts/cargo_dev.sh run -p rport-android-global-audit -- . OUTPUT` from
the repository root. The output is a sorted, tab-separated inventory of path,
kind, scoped declaration identifier, and SHA-256 source-file fingerprint. Duplicate identifiers, source parse
failures, Rust `include!` invocations, and visibly global declarations in other
macro bodies, and unresolved module path overrides are errors. Direct module
path overrides are accepted only when every possible literal path resolves to a
file in the scanned set; nested module paths remain unresolved. Includes can
load code outside the scanned tree and require review; `include_str!` and `include_bytes!` are data.
The scanner audits every crate `src` tree under `crates/` — the sources
linked into the embedded runtime — skipping build-output `target`
directories. It excludes conditions requiring `test`; other configuration
conditions are recorded rather than evaluated.


The source ratchet compares this inventory with a declaration manifest.
Changing a declaring file invalidates its review. It records every immutable,
mutable and foreign static, including aliases and opaque wrappers, plus
`thread_local!`, `lazy_static!` and UniFFI foreign callback vtables.

Run `scripts/android_artifact_size.sh --check` for the production arm64 check.
It complements this syntax pass with rustc's post-expansion MIR from the
actual Android build and an independent check of named linked data. See the
[compiler inventory and its limits](../../docs/android-platform-globals.md#compiler-inventory).
A matching inventory does not establish isolation between sessions.
