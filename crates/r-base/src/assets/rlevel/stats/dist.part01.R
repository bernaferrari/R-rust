# GNU's dist exactly as distance.c arranges for the Euclidean default —
# the lower-triangular rowwise packing classed "dist" with the Size
# attribute hclust consumes.
dist <- function(x, method = "euclidean", diag = FALSE, upper = FALSE, p = 2) {
    x <- as.matrix(x)
    n <- nrow(x)
    d <- numeric(n * (n - 1) / 2)
    k <- 1
    if(n >= 2L) {
        for (i in 1:(n - 1)) {
            for (j in (i + 1):n) {
                d[k] <- if (method == "manhattan") sum(abs(x[i, ] - x[j, ])) else sqrt(sum((x[i, ] - x[j, ])^2))
                k <- k + 1
            }
        }
    }
    out <- structure(d, class = "dist", Size = n, Diag = diag, Upper = upper,
        method = method)
    labs <- dimnames(x)[[1L]]
    if (!is.null(labs)) attr(out, "Labels") <- labs
    out
}

