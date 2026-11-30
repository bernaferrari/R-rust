# GNU's .lm.fit exactly as the raw Cdqrls lattice arranges: coefficients stay
# in pivot order here (lm.fit performs the user-facing inverse permutation),
# unused coefficient rows are zero, and residuals/effects come from dqrsl.
.lm.fit <- function(x, y, tol = 1e-7) {
    if (!is.matrix(x)) stop("'x' is not a matrix")
    if (any(!is.finite(x))) stop("NA/NaN/Inf in 'x'")
    if (any(!is.finite(y))) stop("NA/NaN/Inf in 'y'")
    qz <- qr(x, tol = tol)
    co <- qr.coef(qz, y)
    if (is.matrix(co)) {
        rawcoef <- co[qz$pivot, , drop = FALSE]
        rawcoef[is.na(rawcoef)] <- 0
        dimnames(rawcoef) <- NULL
    } else {
        rawcoef <- co[qz$pivot]
        rawcoef[is.na(rawcoef)] <- 0
        names(rawcoef) <- NULL
    }
    qrmat <- qz$qr
    if (!is.null(colnames(x))) colnames(qrmat) <- colnames(x)
    list(qr = qrmat, coefficients = rawcoef,
         residuals = .lm.qr.resid(qz, y), effects = qr.qty(qz, y),
         rank = qz$rank, pivot = qz$pivot, qraux = qz$qraux,
         tol = tol, pivoted = !identical(qz$pivot, seq_along(qz$pivot)))
}
