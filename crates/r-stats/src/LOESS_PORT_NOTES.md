# GNU loess exact port — current state

The numerical kernel in `loessf.rs` and the registered native adapters in
`loess_native.rs` now implement GNU R's validated loess lattice for the
conformance corpus:

- tessellation/tree growth and bit-reversed cube vertex reconstruction;
- LINPACK QR behavior, including `dqrsl`'s temporary diagonal restoration;
- exact weighted fitted values, diagonal, trace, delta statistics and scale;
- robust symmetric iterations through `lowesw`/`lowesp` pseudovalue refits;
- direct prediction and direct standard errors through `loess_dfit` and
  `loess_dfitse`;
- interpolated prediction and full leverage rows through `loess_ifit` and
  `loess_ise`;
- copy-back `.C`/`.Fortran` surface behavior for the registered routines.

## Oracle evidence

The checked-in native tests compare GNU-printed doubles bitwise for the n=8
oracle:

- `dfitse_matches_gnu_native_oracle`
- `raw_interpolate_exact_matches_gnu_native_oracle`
- `ifit_and_ise_match_gnu_native_oracles`

The public GNU R-level lattice in the baked stats assets now supplies
`loess`, `simpleLoess`, `predict.loess`, `predLoess`, `loess.smooth`, and
`predict` rather than the former primitive compatibility wrapper. Conformance
cases 570, 571, and 983 are the primary end-to-end goldens.

## Important exactness constraints

Do not "clean up" the arithmetic into algebraically equivalent forms without
fresh GNU oracle evidence. In particular:

- LINPACK indexing and statement order preserve rounding behavior.
- `psi` is deliberately carried across vertex/evaluation loops because it
  controls tie ordering.
- `ehg128` Hermite interpolation contraction and the QR rotation contraction
  order are significant on the pinned AArch64 oracle.
- `loess_prune` parameter entries are Fortran tree/value offsets, not total
  allocated workspace lengths.

## Remaining boundaries

This is oracle-exact for the validated conformance surface, not a claim that
every malformed native workspace or every external package ABI use is
implemented. Unusually shaped multi-predictor/direct/native corruption cases
should receive focused GNU oracles before semantic changes.
