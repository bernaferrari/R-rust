## GNU's summary.stepfun exactly — the knot summary prints and answers
## invisibly exactly as the lattice arranges.
summary.stepfun <- function(object, ...) {
    ks <- knots(object)
    cat("Step function with", length(ks), "knots\n")
    invisible(object)
}

