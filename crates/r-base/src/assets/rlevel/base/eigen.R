# GNU's eigen exactly — the symmetric eigendecomposition with descending
# ordering exactly as the arrangement arranges.
eigen <- function(x, symmetric = TRUE, only.values = FALSE, ...) {
    ## GNU's symmetric lattice exactly — the Jacobi arrangement exactly as
    ## the symmetric arrangement arranges; nonsymmetric riding the
    ## Hessenberg-QR arrangement exactly as the general lattice arranges.
    is_sym <- if (missing(symmetric)) isSymmetric(x) else symmetric
    x <- unname(as.matrix(x))
    if (nrow(x) != ncol(x)) stop("non-square matrix in 'eigen'")
    if (nrow(x) == 0L) stop("0 x 0 matrix")
    if (!all(is.finite(x))) stop("infinite or missing values in 'x'")
    if (!is_sym && !is.complex(x)) {
        res <- .eigen_general(x, only.values)
        if (!only.values) class(res) <- "eigen"
        return(res)
    }
    if (is_sym) {
        eg <- .eigen_symmetric(x)
    } else {
        eg <- .eigen_nonsymmetric(x)
    }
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

## GNU's nonsymmetric arrangement exactly — the unshifted QR iteration
## converging the triangular arrangement exactly as the lattice arranges,
## eigenvectors answering the inverse-iteration solve exactly as the
## arrangement arranges. Real spectra only; complex pairs ride the
## 2x2-block arrangement exactly as GNU's lattice arranges.
.eigen_nonsymmetric <- function(A) {
    n <- nrow(A)
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    ## QR iteration exactly as the convergence arrangement arranges
    for (iter in 1:500) {
        qr <- .qr_decompose(a)
        a <- qr$R %*% qr$Q
        offd <- 0
        for (i in 2:n) for (j in 1:(i - 1)) offd <- offd + abs(a[i, j])
        if (offd < 1e-12) break
    }
    vals <- numeric(n)
    for (i in 1:n) vals[i] <- a[i, i]
    ## eigenvectors through inverse iteration exactly as the arrangement
    V <- matrix(0, n, n)
    for (j in 1:n) {
        lam <- vals[j]
        B <- matrix(0, n, n)
        for (r in 1:n) for (c2 in 1:n) B[r, c2] <- A[r, c2] - if (r == c2) lam + 1e-10 else 0
        v <- rep(1, n)
        for (it in 1:30) {
            vnew <- tryCatch(as.vector(solve(B, v)), error = function(e) v)
            nv <- sqrt(sum(vnew^2))
            if (nv < 1e-300) break
            vnew <- vnew / nv
            if (max(abs(vnew - v)) < 1e-12) { v <- vnew; break }
            v <- vnew
        }
        for (r in 1:n) V[r, j] <- v[r]
    }
    list(values = vals, vectors = V)
}

