# ALTREP in Blood

## Writable guest files

A mapping refers to a file entry in one session. A rename or hard link
retains that identity. Removing the last path leaves the entry alive while
a mapped SEXP or open connection still refers to it. A separate open gets its
own mapping lifetime. Unmapping invalidates aliases of that mapping.

The guest format uses little-endian signed 32-bit integers or IEEE binary64
values. The initial extent is fixed. Opening rejects missing or inaccessible
files, directories, partial words, empty files and files beyond the configured
element limit. A truncated file produces a bounds error while it is shorter
than the original extent.

```r
writeBin(c(1L, 2L, 3L), "words", endian = "little")
x <- .Internal(mmap_file("words", "integer", TRUE, TRUE, TRUE))
y <- .Internal(mmap_file("words", "integer"))
x[c(1, 3)] <- c(-2L, NA_integer_)
y[1:3]
.Internal(munmap_file(x))
```

The last three arguments carry the pointer, write and serialization flags.
The pointer flag is preserved for stream compatibility. Blood exposes no
raw host pointers. An in-bounds write that keeps the original storage type
updates the file and becomes visible to aliases and independent mappings.
Type promotion, extension and ordinary replacement on read-only mappings
produce a detached vector. The host can call `Session.map_vector`,
`write_mapped_region` and `unmap_vector`. Host indices are zero-based.
The `with_*` methods always return functional edits.

The heap reads the guest entry directly. A standalone `Value` captures a
snapshot at the time of extraction. Retain a protected `Sexp` when later
reads should see changes. Mapped values and handles are session-local.
Use serialization to transfer them between sessions. Explicitly unmap a
mapping to release its registration when done. Version 3 with serialization enabled records a
path, original extent, type and flags. Restoration resolves that path in
the receiving guest filesystem and checks permissions and size again.
Other streams store the vector contents.

## Registering a class

A host supplies an `AltClass` to one session. Each scalar method receives
immutable state and an in-bounds index. The length callback validates the
state before any element method runs. Scalar callbacks must be total for
every accepted state. Blood function pointers cannot capture a session.
Only register trusted Blood implementations.

```blood
namespace rblood

priv fn counter_length(state: Value) -> Result<u64,Error> {
    if state.kind != .Integer || state.len() != 1 || state.is_na(0) || state.numeric_at(0) < 0.0 {
        return .Err(Error { message: "expected a nonnegative integer length" })
    }
    .Ok(state.numeric_at(0).to_u64())
}

priv fn counter_element(state: Value, i: u64) -> i32 {
    (i+1).to_i32()
}

pub fn install_counter(mut session: Session) fails { Error } {
    session.register_altrep(AltClass { package: "example",name: "counter",
        length: counter_length,read: .Integer(counter_element) })?
    let x = session.make_altrep("example","counter",integer(1000000000))?
    let env = session.global_env()
    let sym = session.install("x")?
    session.define_var(sym,x,env)?
}
```

The reader variant supplies the storage type. Logical and string readers
use `.None` for missing elements. Integer, real and complex readers use R's
NA representations. Raw bytes have no missing sentinel. List elements and
state must be portable R data. Environments, promises, executable code,
external resources, live mappings and nested custom classes cannot be
captured in state.

Optional region methods return a dense vector of exactly the requested
length and type. Summary callbacks may decline an operation with `.None`.
A paired encoder and decoder can version the state. The default codec
uses the state itself. Version 3 streams include the package and class
symbols, SEXPTYPE, state and attributes. Decoding requires registration by
the receiving host. It never loads a native library from a class name.
Version 2 and classes with serialization disabled use bounded dense output.

The [run-length implementation](runs.blood) provides examples for six
atomic types. Large `inverse.rle()` results keep exclusive run endpoints
and values. This permits indexed reads, summaries, equality and re-encoding
without allocating the expanded vector. Version 3 streams for these classes
require the corresponding `rblood` readers. The [class cases](classes_tests.blood)
include list access, invalid regions and cross-session decoding.

## Optional operations for large vectors

A class can provide `slice_state(state, start, count)` to represent a
contiguous window in the same class. Indices start at zero. The result
must describe exactly `count` elements. The `duplicate_state(state, deep)`
hook uses the same class and preserves the original length. A `coerce`
hook can return a value of the requested storage type or decline with
`.None`. The `sorted` and `no_missing` hooks supply ordering and missingness
information. See [AltClass](classes.blood) for the signatures.

[Region summaries](reduce.blood) read numeric data in blocks of up to
8,192 elements. Run-length vectors can instead use run counts as weights.
[Scalar transforms and windows](windows.blood) can preserve compressed
storage. Attributes, incompatible types and operations without a lazy
implementation can still require expansion subject to the dense limit.
