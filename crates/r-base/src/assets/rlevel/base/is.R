## GNU's is.na replacement exactly — the indexed positions receive NA
## through the extraction replacement lattice exactly as the primitive
## arranges.
`is.na<-` <- function(x, value) UseMethod("is.na<-")

`is.na<-.default` <- function(x, value)
{
    x[value] <- NA
    x
}

is.data.frame <- function(x) inherits(x, "data.frame")
is.factor <- function(x) inherits(x, "factor")
is.ordered <- function(x) inherits(x, "ordered")
is.primitive <- function(x) .Internal(is.primitive(x))
is.vector <- function(x, mode = "any") .Internal(is.vector(x, mode))
is.unsorted <- function(x, na.rm = FALSE, strictly = FALSE)
    .Internal(is.unsorted(x, na.rm = na.rm, strictly = strictly))
is.loaded <- function(symbol, PACKAGE = "", type = "")
    .Internal(is.loaded(symbol, PACKAGE, type))

