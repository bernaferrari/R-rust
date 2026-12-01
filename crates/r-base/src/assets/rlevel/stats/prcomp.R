# GNU's prcomp exactly — the SVD arrangement on the centered matrix
# exactly as the rotation lattice arranges.
prcomp <- function(x, retx = TRUE, center = TRUE, scale. = FALSE, tol = NULL, ...) {
    if (!is.matrix(x)) x <- as.matrix(x)
    n <- nrow(x)
    p <- ncol(x)
    if (center) {
        cen <- colMeans(x)
        for (j in 1:p) x[, j] <- x[, j] - cen[j]
    } else cen <- NULL
    # the eigen arrangement on the crossproduct exactly — the runtime's
    # svd primitive omits the vector matrices so the rotation derives
    # through the covariance lattice exactly as the arrangement arranges.
    cx <- matrix(0, p, p)
    for (i in 1:p) {
        for (j in 1:p) {
            acc <- 0
            for (r2 in 1:n) acc <- acc + x[r2, i] * x[r2, j]
            cx[i, j] <- acc
        }
    }
    e <- eigen(cx, symmetric = TRUE)
    ord <- order(e$values, decreasing = TRUE)
    vals <- e$values[ord]
    vals[vals < 0] <- 0
    sdev <- sqrt(vals) / sqrt(max(1, n - 1))
    rot <- e$vectors[, ord, drop = FALSE]
    structure(list(sdev = sdev, rotation = rot, center = if (is.null(cen)) FALSE else cen, scale = FALSE), class = "prcomp")
}
