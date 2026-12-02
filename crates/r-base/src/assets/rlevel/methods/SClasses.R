## GNU's representation exactly — the slot-definition lattice exactly as
## methods arranges.
representation <- function(...) {
    value <- list(...)
    anames <- names(value)
    if (is.null(anames)) anames <- rep("", length(value))
    for (i in seq_along(value)) {
        ei <- value[[i]]
        if (!is.character(ei) || length(ei) != 1)
            stop(gettextf("element %d of the representation was not a single character string",
                i), domain = NA)
    }
    structure(value, class = "representation")
}



is <- function(object, class2) {
    if (missing(class2)) return(extends(class(object)[[1L]]))
    .Internal(is(object, class2))
}

.rportClassDefinition <- function(name, slots, superClasses, where,
                                  package = getPackageName(where), ...) {
    makeClassRepresentation(name, slots, superClasses, where = where,
                            package = package, ...)
}
