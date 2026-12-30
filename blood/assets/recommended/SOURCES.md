# Recommended package data

The CLI mounts these unchanged serialized datasets into the guest library when
the assets are available. The interpreter reads them with its Blood decompressor
and workspace loader. It does not load the host packages.

* [MASS 7.3-66](https://github.com/cran/MASS/tree/09cbdbe741b14d88191a14972e7044ed31285746/data)
  by Brian Ripley, Bill Venables and collaborators supplies `anorexia.rda`,
  `Cars93.rda`, `hills.rda`, `muscle.rda`, `oats.rda` and `ships.rda` under GPL-2 or GPL-3. See the upstream documentation
  for [anorexia](https://github.com/cran/MASS/blob/09cbdbe741b14d88191a14972e7044ed31285746/man/anorexia.Rd)
  and [muscle](https://github.com/cran/MASS/blob/09cbdbe741b14d88191a14972e7044ed31285746/man/muscle.Rd).
* [nlme 3.1-173](https://github.com/cran/nlme/tree/6d0287f8c81795711dcad247d4d32f61fa03eeca/data)
  by José Pinheiro, Douglas Bates and collaborators supplies
  [Orthodont](https://github.com/cran/nlme/blob/6d0287f8c81795711dcad247d4d32f61fa03eeca/man/Orthodont.Rd)
  and [CITATION](https://github.com/cran/nlme/blob/6d0287f8c81795711dcad247d4d32f61fa03eeca/inst/CITATION)
  under GPL version 2 or later.
* [survival 3.8-13](https://github.com/cran/survival/blob/3.8-13/data/cancer.rda)
  by Terry M. Therneau and collaborators supplies the original `cancer.rda`
  archive under LGPL version 2 or later. Its [aml and leukemia datasets](https://github.com/cran/survival/blob/3.8-13/man/aml.Rd)
  are from Rupert G. Miller, *Survival Analysis* (1997).
* [Matrix 1.7-8](https://github.com/cran/Matrix/blob/1.7-8/inst/NEWS.Rd)
  supplies its package news for the guest news reader under GPL version
  2 or later.
