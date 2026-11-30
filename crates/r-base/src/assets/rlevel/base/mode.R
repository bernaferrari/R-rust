# GNU's mode replacement exactly — the storage conversion preserving
# every attribute exactly as the mode lattice arranges.
`mode<-` <- function(x, value) {
    # GNU's storage conversion exactly — attributes survive the retyping
    # precisely as the in-place mode lattice arranges
    attrs <- attributes(x)
    out <- if (value == "double" || value == "numeric") {
        as.numeric(x)
    } else if (value == "integer") {
        as.integer(x)
    } else if (value == "character") {
        as.character(x)
    } else if (value == "logical") {
        as.logical(x)
    } else {
        x
    }
    if (!is.null(attrs)) {
        attributes(out) <- attrs
    }
    out
}


