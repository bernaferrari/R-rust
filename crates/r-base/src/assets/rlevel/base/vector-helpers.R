# Adapted from GNU R src/library/base/R (GPL-2.0-or-later).
logb <- function (x, base = exp(1))
if (missing(base)) log(x) else log(x, base)

mat.or.vec <- function (nr, nc)
if (nc == 1L) numeric(nr) else matrix(0, nr, nc)
