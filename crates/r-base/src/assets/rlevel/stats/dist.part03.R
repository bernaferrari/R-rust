# GNU's as.matrix.dist exactly — the symmetric expansion exactly as the
# distance lattice arranges.
as.matrix.dist <- function(x, ...) {
    n <- attr(x, "Size")
    m <- matrix(0, n, n)
    idx <- 1
    if(n >= 2L) {
        for (j in 1:(n - 1)) {
            for (i in (j + 1):n) {
                m[i, j] <- x[idx]
                m[j, i] <- x[idx]
                idx <- idx + 1
            }
        }
    }
    labels <- attr(x, "Labels")
    if(is.null(labels)) labels <- seq_len(n)
    dimnames(m) <- list(labels, labels)
    m
}


# GNU's labels.dist exactly — the Labels attribute exactly as the
# arrangement arranges.
labels.dist <- function(object, ...) attr(object, "Labels")

