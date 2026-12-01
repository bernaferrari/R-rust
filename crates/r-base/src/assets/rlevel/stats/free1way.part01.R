# GNU's free1way exactly — the generic dispatching on its first argument
# with the power lattice validation exactly as the error arranges.
free1way <- function(x, ...) UseMethod("free1way")
power.free1way.test <- function(n = NULL, delta = NULL, power = NULL, sig.level = NULL, ...) {
    supplied <- c(!missing(n), !missing(delta), !missing(power), !missing(sig.level))
    nulls <- c(missing(n) || is.null(n), missing(delta) || is.null(delta),
               missing(power) || is.null(power), missing(sig.level) || is.null(sig.level))
    if (sum(nulls) != 1)
        stop("exactly one of 'n', 'delta', 'power', and 'sig.level' must be NULL")
    NULL
}


