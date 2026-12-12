# Android platform global policy

Android embedding must not accidentally depend on translated process globals.
The runtime still contains C-shaped fallback state while the port is being
sessionized, so each discovered declaration must be classified in
`docs/android-platform-global-declarations.tsv`. An earlier file-level
allowlist was removed; it never approved individual declarations.

Every reviewed declaration records its source file's SHA-256; editing that file
invalidates its classifications until reviewed again. This does not track changes
in external type definitions or macro expansions.

This check verifies that declarations are inventoried. A passing inventory does
not approve `sessionize` or `platform-replace` entries as safe. The remaining
condition class filters, parser warnings, formatting and dispatch context,
device recursion flags, elapsed-time origin, translation directories and
process environment policy are tracked in `rport-eotc`. The inventory names
their actual declaration files after the module splits and distinguishes
test-only instrumentation from production state.

The checked policy is:

- `allow-session-dispatch`: compatibility state that exists to route legacy
  C-shaped calls into the active `RSession`.
- `allow-immutable`: immutable process sentinels or caches. These must not hold
  session-varying values.
- `allow-test`: test-only locks used to serialize global fallback tests.
- `allow-process`: intentional process resources, including panic-hook setup
  and collision-free temporary-name allocation across independent sessions.
- `sessionize`: real runtime state that must move into `RInstance` before the
  corresponding feature is Android-facing.
- `platform-replace`: platform state that must be provided by an Android host
  bridge or explicit session/device owner.
- `disabled-android`: desktop, fork, Tcl/Tk, X11, or process-startup code that
  is outside the Android embedding surface.

The syntax-based scanner visits every crate source tree, including support
modules. It skips declarations under conditions requiring `test` and rejects
symlinks at and below the crates directory. It records each recognized
`static mut`, immutable and foreign statics, `thread_local!`, and `lazy_static!`.
Immutable statics require review even when their type is an alias or an opaque
wrapper; their name does not establish the absence of interior mutability. Conditions and enclosing
scopes are part of a declaration's identifier. The scanner checks all source
files conservatively, so separately included test-only files can still appear.
It does not resolve arbitrary macro expansions or the module graph; a passing inventory is not a complete semantic global-state audit.
Rust `include!` invocations and macro bodies that visibly declare globals or
contain an `include!` outside recognized macros are errors; included Rust code
may lie outside the scanned tree. A direct module path override is accepted only
when every literal path, including those nested in `cfg_attr`, resolves to a
file in the scanned set. Overrides in nested scopes remain rejected until their
module paths can be verified.

UniFFI 0.32 emits a process-wide atomic pointer for each foreign trait.
For example, `#[uniffi::export(callback_interface)]` on `SessionCallback`
emits `UNIFFI_TRAIT_CELL_SESSIONCALLBACK`. It stores the host's callback
vtable. Individual handles and operation data live with the callback objects.
The scanner records the generated cell as `uniffi-callback` and fingerprints
the defining Rust source. It recognizes renamed attributes by their foreign
trait flags, including `with_foreign` and `rust, foreign`.

Run the ratchet with:

```bash
scripts/check_android_globals.sh
```

`scripts/android_toolchain_check.sh` runs the same check before cross-compiling.
If a new mutable global appears, classify that declaration in the TSV and either move it into
session state, gate it out of Android, or document why it is immutable/test-only.

## Linked globals diagnostic

After building the unstripped Android library, run the following with the NDK
LLVM tools on PATH. Keep the matching Cargo dep-info file alongside the library.

```bash
python3 scripts/check_android_linked_globals.py target/aarch64-linux-android/release/libr_uniffi.so
```

The diagnostic checks the locked UniFFI macro and core checksums, inspects the
final Cargo dep-info for local Rust modules outside the audited source trees,
and compares demangled runtime data symbols with full module and declaration
names. It reports unclassified named data even when no macro invocation
contains a literal `static`. Run the source check first to validate every
manifest row, including declarations absent from this configuration.

This diagnostic runs separately from release approval. It covers named
`r_*` symbols retained by the linker. It cannot establish the absence of
anonymous, stripped, optimized-out, renamed or third-party state. The
dep-info check covers local Rust source paths reported by Cargo and excludes
vendored dependencies and host build scripts. It cannot prove that an
imported alias retained its behavior or that sessions are isolated.
