## GNU's svd exactly as base/R/svd.R — validation riding the upstream
## arrangement, the decomposition answering through the faer kernel.
svd <- function(x, nu = min(n, p), nv = min(n, p), LINPACK = FALSE) {
    if (!missing(LINPACK))
        stop("the LINPACK argument has been defunct since R 3.1.0")
    x <- as.matrix(x)
    if (any(!is.finite(x))) stop("infinite or missing values in 'x'")
    dx <- dim(x)
    n <- dx[1L]
    p <- dx[2L]
    if (!n || !p) stop("a dimension is zero")
    .svd(x, nu, nv)
}

