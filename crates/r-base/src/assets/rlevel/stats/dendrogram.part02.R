# GNU's dendrapply (from src/library/stats/R/dendrogram.R).
dendrapply <- function(X, FUN, ...) {
    FUN <- match.fun(FUN)
    if (!inherits(X, "dendrogram")) stop("'X' is not a dendrogram")
    Napply <- function(d) {
        r <- FUN(d, ...)
        if (!is.leaf(d)) {
            if (!is.list(r)) r <- as.list(r)
            if (length(r) < (n <- length(d))) r[seq_len(n)] <- vector("list", n)
            r[] <- lapply(seq_along(d), function(i) Napply(d[[i]]))
        }
        r
    }
    Napply(X)
}
