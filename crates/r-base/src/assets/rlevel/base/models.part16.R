# GNU's case.names/variable.names exactly — the dimnames lattice exactly
# as the margin arrangements arrange.
case.names <- function(object, ...) UseMethod("case.names")
case.names.default <- function(object, ...) {
    dn <- dimnames(object)
    if (is.null(dn)) rownames(object) else dn[[1]]
}
variable.names <- function(object, ...) UseMethod("variable.names")
variable.names.default <- function(object, ...) {
    dn <- dimnames(object)
    if (is.null(dn)) colnames(object) else dn[[2]]
}

