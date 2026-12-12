# nlminb PORT transliteration map

The R wrapper in `crates/r-base/src/assets/rlevel/stats/nlminb.R` calls
`port_ivset` and `port_nlminb`. The adapter in
`crates/r-base/src/primitives/port_native.rs` binds a fresh parameter vector
for each evaluation. The numerical driver in `crates/r-stats/src/port/`
keeps the iteration state across calls. Preserve the order of operations
from `r-source/src/library/stats/src/portsrc.f` and check numerical changes
against the pinned GNU R oracle.

Case `1242_nlminb_drivers` checks all six combinations of bounds and
derivatives, including saved callback arguments, counters, convergence,
malformed derivatives and iteration limits. Case `656_nlminb` checks the
one-dimensional finite-difference path.

## Reverse-communication contract

`port.c` calls the drivers repeatedly. `iv[1]` (Fortran `IV(1)`) controls the
caller contract:

- `1`: evaluate the objective at the current `x` and re-enter;
- `2`: evaluate gradient/Hessian at the current `x` and re-enter;
- `< 3` continues iteration; `>= 3` terminates.

`C_port_nlminb` chooses among six drivers:

| callback/bounds | driver |
| --- | --- |
| no bounds, no gradient | `DRMNF` |
| bounds, no gradient | `DRMNFB` |
| no bounds, analytic gradient | `DRMNG` |
| bounds, analytic gradient | `DRMNGB` |
| no bounds, gradient + Hessian | `DRMNH` |
| bounds, gradient + Hessian | `DRMNHB` |


`DRMNF` is a finite-difference wrapper around `DRMNG` plus `DS7GRD`.
`DRMNFB` is the bounded finite-difference wrapper around `DRMNGB` plus
`DS3GRD`. Therefore the first numerical milestone is the analytic-gradient
unbounded chain (`DRMNG`), because `DRMNF` reuses it once `DS7GRD` exists.

## Dependency closures measured from the pinned source

The following closure was measured mechanically by scanning fixed-form
`CALL` statements in `portsrc.f`. Routines listed as external are the small
C replacements in `port.c`; they still require Rust equivalents, but they are
not large Fortran transliterations. Line counts are inclusive source-line
spans of the internal closure units and therefore overlap shared helpers only
once per listed unit, not once per use.

### `DRMNF` — unbounded finite differences

Internal closure (14 routines, about 2249 source lines):

`da7sst dd7dog dl7itv dl7ivm dl7tvm dl7upd dl7vml dparck drmnf drmng ds7grd dv7dfl dv7vmp dw7zbf`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7scp`

Direct calls:

`divset drmng ds7grd dv7scp`

### `DRMNG` — unbounded analytic gradient

Internal closure (12 routines, about 1893 source lines):

`da7sst dd7dog dl7itv dl7ivm dl7tvm dl7upd dl7vml dparck drmng dv7dfl dv7vmp dw7zbf`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7scp`

### `DRMNFB` — bounded finite differences

Internal closure (19 routines, about 2689 source lines):

`da7sst dd7dgb dd7dog dh2rfa dl7itv dl7ivm dl7tvm dl7upd dl7vml dparck dq7rsh drmnfb drmngb ds3grd dv7dfl dv7shf dv7vmp dw7zbf i7shft`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7ipr dv7scp`

Direct calls:

`divset drmngb ds3grd dv7scp`

### `DRMNGB` — bounded analytic gradient

Internal closure (17 routines, about 2267 source lines):

`da7sst dd7dgb dd7dog dh2rfa dl7itv dl7ivm dl7tvm dl7upd dl7vml dparck dq7rsh drmngb dv7dfl dv7shf dv7vmp dw7zbf i7shft`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7ipr dv7scp`

### `DRMNH` — unbounded analytic Hessian

Internal closure (10 routines, about 2214 source lines):

`da7sst dd7dup dg7qts dl7itv dl7ivm dl7srt dparck drmnh ds7lvm dv7dfl`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7scp`

### `DRMNHB` — bounded analytic Hessian

Internal closure (18 routines, about 2744 source lines):

`da7sst dd7dup dg7qsb dg7qts dh2rfa dl7itv dl7ivm dl7srt dparck dq7rsh drmnhb ds7bqn ds7ipr ds7lvm dv7dfl dv7shf dv7vmp i7shft`

External utility surface:

`ditsum divset dv2axy dv7cpy dv7ipr dv7scp i7pnvr`

## Milestone order

1. **Utility/state substrate.** Port `iv`/`v` indexing, `Rf_divset`/`DV7DFL`,
   the small `port.c` vector helpers, parameter checking `DPARCK`, and the
   reverse-communication state machine. Validate `C_port_ivset` bit-for-bit.
2. **Unbounded analytic-gradient chain.** Transliterate `DRMNG` plus
   `DA7SST`, `DD7DOG`, `DL7ITV`, `DL7IVM`, `DL7TVM`, `DL7UPD`, `DL7VML`,
   `DV7VMP`, and `DW7ZBF`. This is the core trust-region/Newton iteration.
3. **Unbounded finite differences.** Add `DS7GRD` and `DRMNF`; validate
   evaluation counts and iteration histories exactly.
4. **Bounded analytic/finite-difference chains.** Add the bound projection
   and active-set helpers (`DD7DGB`, `DH2RFA`, `DQ7RSH`, `DV7SHF`, `I7SHFT`),
   then `DRMNGB`, `DS3GRD`, `DRMNFB`.
5. **Hessian chains.** Add the Hessian factor/update family and `DRMNH`,
   then the bounded Hessian family and `DRMNHB`.
6. **Native registration.** Replace the temporary R-level `nlminb` fallback
   with the exact GNU `nlminb.R` asset and wire `C_port_ivset` /
   `C_port_nlminb` through `.Call` registration.

## Oracle protocol

At every step capture the pinned GNU result and the Rust result for:

- `par`, `objective`, `convergence`, `iterations`, `evaluations`, `message`;
- trace output where `control$trace` enables it;
- initial violation and callback-error paths;
- bounded and unbounded runs;
- finite-difference, analytic-gradient, and analytic-Hessian runs.

Run the full cross-world sweep on a clean export of the candidate:

```sh
tmp=$(mktemp -d)
git archive HEAD | tar -x -C "$tmp"
cd "$tmp"
RUST_MIN_STACK=33554432 RPORT_SWEEP_FULL=1 \
  scripts/cargo_dev.sh test -p r-runtime --lib conformance_sweep -- \
  --ignored --nocapture
```

Expected gate: `pass: 1215, output-mismatch: 0, no-golden: 0, parse-skip: 0,
eval-error: 0`.

## Numerical conventions

Follow the existing `optimlbfgsb.rs` and `lbfgsb/` structure: driver state is
explicit, callback errors propagate unchanged, workspace admission happens
before evaluation, and reverse communication is represented as a resumable
state machine rather than callbacks hidden inside Fortran-shaped routines.
Use explicit `mul_add` where Fortran contraction is observable; do not use
repo-wide formatting or bitwise-risk refactoring.
