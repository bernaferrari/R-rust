## La.svd exactly as GNU's Lapack arrangement answers — the transpose
## riding the same decomposition so varimax's u %*% vt lattice matches.
La.svd <- function(x, nu = min(n, p), nv = min(n, p)) {
    dx <- dim(x)
    n <- dx[1L]
    p <- dx[2L]
    s <- .svd(x, nu, nv)
    list(d = s$d, u = s$u, vt = t(s$v))
}


