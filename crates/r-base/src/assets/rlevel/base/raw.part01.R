## GNU verbatim from src/library/base/R/raw.R: the conversion routines are
## internal vectorized primitives. Keeping them in R makes the million-element
## upstream utf8.R lattice quadratic in interpretation and allocation.
utf8ToInt <- function(x) .Internal(utf8ToInt(x))
intToUtf8 <- function(x, multiple = FALSE, allow_surrogate_pairs = FALSE)
    .Internal(intToUtf8(x, multiple, allow_surrogate_pairs))
