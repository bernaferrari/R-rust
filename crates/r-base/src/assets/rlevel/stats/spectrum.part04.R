# GNU's plot.spec subroutines — the coherency and phase panels access the
# object members directly, erroring on atomic input exactly as the $
# lattice arranges.
plot.spec.coherency <- function(x, ...) {
    coh <- x$coh
    invisible(coh)
}

plot.spec.phase <- function(x, ...) {
    ph <- x$phase
    invisible(ph)
}


