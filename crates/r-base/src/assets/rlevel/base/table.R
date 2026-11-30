as.table <- function(x, ...) UseMethod("as.table")

as.table.default <- function(x, ...) {
    if (inherits(x, "table")) return(x)
    if (!(is.array(x) || is.numeric(x))) stop("cannot coerce to a table")
    if (!is.array(x)) {
        n <- names(x)
        dim(x) <- length(x)
        if (length(n)) dimnames(x) <- list(n)
    }
    d <- dim(x)
    dn <- dimnames(x)
    if (is.null(dn)) dn <- vector("list", length(d))
    for (i in seq_along(d)) {
        if (is.null(dn[[i]])) dn[[i]] <- make.unique(rep_len(LETTERS, d[i]), sep = "")
    }
    dimnames(x) <- dn
    class(x) <- c("table", oldClass(x))
    x
}

