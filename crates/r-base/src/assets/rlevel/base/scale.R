# GNU's scale exactly — centering and scaling exactly as the arrangement
# arranges.
scale <- function(x, center = TRUE, scale = TRUE) {
    nr <- nrow(x)
    nc <- ncol(x)
    out <- matrix(0, nr, nc)
    for (j in 1:nc) {
        ctr <- 0
        if (is.logical(center) && center) {
            acc <- 0
            for (i in 1:nr) acc <- acc + x[i, j]
            ctr <- acc / nr
        } else if (!is.logical(center)) {
            ctr <- center[j]
        }
        sdv <- 1
        if (is.logical(scale) && scale) {
            acc <- 0
            for (i in 1:nr) acc <- acc + (x[i, j] - ctr)^2
            sdv <- sqrt(acc / (nr - 1))
        }
        for (i in 1:nr) out[i, j] <- (x[i, j] - ctr) / sdv
    }
    out
}


