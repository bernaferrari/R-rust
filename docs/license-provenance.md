# License and Provenance

This document inventories the license inputs and upstream derivation chain
present in the repository. It is a provenance record, not legal advice. When a
license fact is not recorded in the sources, this document says so rather than
inferring one.

## Project license posture

- The workspace metadata declares `GPL-2.0-or-later` in the root `Cargo.toml`;
  workspace crates inherit that metadata unless their manifest repeats the same
  license explicitly.
- `README.md` declares **GPL-2.0-or-later**, matching upstream R, and
  `NOTICE.md` instructs release artifacts to keep the upstream R license text
  and source-map documentation together.
- The root `LICENSE` contains the GNU General Public License, version 2. The
  root `COPYING` is a byte-identical copy of that text. Both names are kept
  because Rust tooling conventionally discovers `LICENSE`, while GNU R and the
  repository's own notices refer to `COPYING`.
- The `or-later` part of the posture comes from the project metadata and the
  upstream R permission notices; the included license document itself is the
  GPL-2.0 text.

## GNU R derivation chain

R-rust is a source-anchored Rust transliteration and behavioral port of
selected GNU R runtime, evaluator, math, statistics, and graphics behavior. It
is not a wrapper around an installed GNU R process. The repository does not
document a specification-only clean-room process; it documents direct upstream
source anchors in `docs/upstream-port-map.tsv`. That provenance is why the GNU
R license is treated as load-bearing for the Rust implementation.

GNU R is distributed under GPL-2.0-or-later. The embedded upstream R files
carry notices of the form:

> This program is free software; you can redistribute it and/or modify it under
> the terms of the GNU General Public License as published by the Free Software
> Foundation; either version 2 of the License, or (at your option) any later
> version.

Two pinned upstream inputs have different roles and commits:

- `oracle/r-oracle.json` pins the behavioral oracle to `wch/r-source` commit
  `bac583951b728e97b9786804d3b4081f0fe18df5`.
- `crates/r-runtime/upstream` vendors 118 base R source files from `wch/r-source`
  commit `d4cc5d9e196a144bbb087a798bb945b37121383b`, together with that input's
  `COPYING` and a per-file hash manifest. Its manifest records the license as
  `GPL-2.0-or-later` and the GPL-2 text SHA-256 as
  `e6d6a009505e345fe949e1310334fcb0747f28dae2856759de102ab66b722cb4`, the same
  hash as the root `LICENSE`/`COPYING` at the time this document was written.

`r-source/` is an optional, ignored local reference checkout used for audits
and regeneration. It is not required for a clean build and is not itself a
repository license input.

## Numeric and Fortran lineage

`r-math`, parts of `r-base`, and parts of `r-stats` transliterate numerical
routines whose GNU R implementations themselves carry older netlib, Fortran,
and algorithmic provenance. The Rust sources retain authorship and source
comments in the individual modules; the most material lattice is:

- GNU R `nmath` distribution and special-function routines, including work by
  Ross Ihaka, the R Core Team, Catherine Loader, Morten Welinder, and others,
  under GNU R's GPL-2.0-or-later notices.
- netlib/SLATEC and specfun lineage for routines such as gamma and the Cody
  Bessel functions, and ACM TOMS 708 for the incomplete-beta implementation.
  The source comments identify the authors and publications. The oldest
  netlib-derived files visible through the GNU R reference do not consistently
  carry a standalone license grant separate from their inclusion in GNU R;
  this repository does not invent one.
- LINPACK routines used by QR/LOESS code. The copied Fortran comments in the
  GNU R reference identify LINPACK authorship and dates but do not include a
  separate license grant in those routine headers. No public-domain or other
  license conclusion is made here.
- LAPACK-derived condition-number and factorization kernels in
  `crates/r-base/src/lapack.rs`. The GNU R reference checkout carries netlib
  LAPACK's BSD-like license at `src/modules/lapack/LICENSE`; because that
  checkout is optional, the relevant text is reproduced below.
- LOESS (`crates/r-stats/src/loessf.rs`) derives from Cleveland, Grosse, and
  Shyu's AT&T Fortran implementation. The permission notice carried by the
  upstream Fortran is reproduced below.
- `crates/r-stats/src/cpoly.rs` documents its Jenkins-Traub/TOMS Algorithm 419
  lineage through GNU R's `src/main/complex.c`; the GNU R file carries the
  project GPL notice.

### netlib LAPACK reference license

The following is the license text carried by the GNU R reference checkout at
`r-source/src/modules/lapack/LICENSE` for the LAPACK sources consulted by the
port. Placeholder lines are part of that upstream text.

```text
Copyright (c) 1992-2023 The University of Tennessee and The University
                        of Tennessee Research Foundation.  All rights
                        reserved.
Copyright (c) 2000-2023 The University of California Berkeley. All
                        rights reserved.
Copyright (c) 2006-2023 The University of Colorado Denver.  All rights
                        reserved.

$COPYRIGHT$

Additional copyrights may follow

$HEADER$

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

- Redistributions of source code must retain the above copyright
  notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
  notice, this list of conditions and the following disclaimer listed
  in this license in the documentation and/or other materials
  provided with the distribution.

- Neither the name of the copyright holders nor the names of its
  contributors may be used to endorse or promote products derived from
  this software without specific prior written permission.

The copyright holders provide no reassurances that the source code
provided does not infringe any patent, copyright, or any other
intellectual property rights of third parties.  The copyright holders
disclaim any liability to any recipient for claims brought against
recipient by any third party for infringement of that parties
intellectual property rights.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### AT&T LOESS permission notice

The upstream `loessf.f` header records:

```text
The authors of this software are Cleveland, Grosse, and Shyu.
Copyright (c) 1989, 1992 by AT&T.
Permission to use, copy, modify, and distribute this software for any
purpose without fee is hereby granted, provided that this entire notice
is included in all copies of any software which is or includes a copy
or modification of this software and in all copies of the supporting
documentation for such software.
THIS SOFTWARE IS BEING PROVIDED "AS IS", WITHOUT ANY EXPRESS OR IMPLIED
WARRANTY. IN PARTICULAR, NEITHER THE AUTHORS NOR AT&T MAKE ANY
REPRESENTATION OR WARRANTY OF ANY KIND CONCERNING THE MERCHANTABILITY
OF THIS SOFTWARE OR ITS FITNESS FOR ANY PARTICULAR PURPOSE.
```

## Bundled font

`crates/r-graphics-engine` embeds DejaVu Sans regular, bold, oblique, and
bold-oblique faces in compiled renderers. The upstream license and notices are
preserved in `crates/r-graphics-engine/assets/DejaVu-LICENSE.txt`. Release
packages copy that file beside this provenance document as
`docs/licenses/DejaVu-LICENSE.txt`.

The font license file states that DejaVu changes are in the public domain and
reproduces the Bitstream Vera and Arev permission notices. Those notices have
their own attribution, renaming, and no-warranty terms.

## Third-party build dependencies

Rust crates, UniFFI, Gradle/Android inputs, JavaScript dependencies, and system
libraries retain their own licenses. `Cargo.lock` pins Rust dependency versions
but is not a license inventory. This repository currently does not generate a
complete third-party dependency license report for release bundles; consumers
redistributing binaries should perform that audit for their shipping target.

## Known provenance limits

- The source map is the authoritative module-level upstream index, but it is
  not a per-line copyright audit.
- The oldest netlib/LINPACK license posture is documented as uncertain where
  the consulted sources do not carry explicit license text.
- Including upstream permission notices in this document records provenance;
  it does not decide whether every Rust transliteration is legally a copy,
  derivative work, or independent implementation of its cited algorithm.
