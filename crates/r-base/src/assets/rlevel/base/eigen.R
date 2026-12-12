eigen <- function(x, symmetric, only.values = FALSE, EISPACK = FALSE) {
    x <- unname(as.matrix(x))
    if (nrow(x) != ncol(x)) stop("non-square matrix in 'eigen'")
    if (nrow(x) == 0L) stop("0 x 0 matrix")
    if (!all(is.finite(x))) stop("infinite or missing values in 'x'")
    if (missing(symmetric)) symmetric <- isSymmetric.matrix(x)
    if (!symmetric) {
        res <- .eigen_general(x, only.values)
        if (!only.values) class(res) <- "eigen"
        return(res)
    }
    if (is.complex(x)) {
        # The complex Schur driver expects a full matrix. Reconstruct
        # the Hermitian input from its lower triangle.
        upper <- upper.tri(x)
        x[upper] <- Conj(t(x))[upper]
        diag(x) <- Re(diag(x))
        z <- .eigen_general(x, only.values)
        z$values <- Re(z$values)
        ord <- order(z$values, decreasing = TRUE)
    } else {
        z <- .Internal(La_rs(x, only.values))
        ord <- rev(seq_along(z$values))
    }
    if (only.values) list(values = z$values[ord], vectors = NULL)
    else structure(list(values = z$values[ord], vectors = z$vectors[, ord, drop = FALSE]),
                   class = "eigen")
}

print.eigen <- function (x, ...) {
    cat("eigen() decomposition\n")
    print(unclass(x), ...)
    invisible(x)
}
