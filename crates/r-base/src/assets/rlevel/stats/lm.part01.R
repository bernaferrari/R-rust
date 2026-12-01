# GNU's .lm.fit exactly — the raw registered Cdqrls lattice. Coefficients
# remain in pivot order here; lm.fit performs the user-facing inverse
# permutation and NA padding.
.lm.fit <- function(x, y, tol = 1e-07) .Call(C_Cdqrls, x, y, tol, check=TRUE)
