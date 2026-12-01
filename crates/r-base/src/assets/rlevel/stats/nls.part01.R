# GNU's nls.control exactly — the default arrangement exactly as the
# control lattice arranges.
nls.control <- function(maxiter = 50, tol = 1e-05, minFactor = 1/1024, printEval = FALSE, warnOnly = FALSE) {
    list(maxiter = maxiter, tol = tol, minFactor = minFactor, printEval = printEval, warnOnly = warnOnly)
}
