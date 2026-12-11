eigen <- function(x, symmetric = TRUE, only.values = FALSE, ...) {
    is_sym <- if (missing(symmetric)) isSymmetric(x) else symmetric
    x <- unname(as.matrix(x))
    if (nrow(x) != ncol(x)) stop("non-square matrix in 'eigen'")
    if (nrow(x) == 0L) stop("0 x 0 matrix")
    if (!all(is.finite(x))) stop("infinite or missing values in 'x'")
    if (!is_sym) {
        res <- .eigen_general(x, only.values)
        if (!only.values) class(res) <- "eigen"
        return(res)
    }
    eg <- .eigen_symmetric(x)
    ord <- order(eg$values, decreasing = TRUE)
    n <- length(eg$values)
    vals <- eg$values[ord]
    if (only.values) {
        return(structure(list(values = vals, vectors = NULL), class = "eigen"))
    }
    vecs <- matrix(0, n, n)
    for (r in 1:n) {
        for (c2 in 1:n) vecs[r, c2] <- eg$vectors[r, ord[c2]]
    }
    structure(list(values = vals, vectors = vecs), class = "eigen")
}
