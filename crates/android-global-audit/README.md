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

The Android release gate compares this inventory with the declaration-level
manifest. Each classification carries the source-file fingerprint reviewed; a
change to any byte in that file requires re-review. This does not detect changes
in imported types or macro definitions elsewhere. Classification is an inventory, not an approval of session isolation. It detects mutable
statics (including immutable and foreign declarations) and declarations inside
`thread_local!` and `lazy_static!`. It also models the atomic callback vtable cells generated
by UniFFI foreign trait exports. All immutable statics need review because
type aliases and wrappers can hide interior mutability; their inventory kind is
not a claim that the value is safe. It does not expand arbitrary macros or follow module inclusion to determine
whether a file is compiled. A macro can generate state without spelling a
literal declaration in its body. Those limitations require further review before
the inventory can replace the Android release check.


For a separate check of linked state, see the [Android platform global
policy](../../docs/android-platform-globals.md#linked-globals-diagnostic).
The diagnostic checks the actual Cargo input graph and named data symbols
retained in an unstripped library, including globals produced by macros.
