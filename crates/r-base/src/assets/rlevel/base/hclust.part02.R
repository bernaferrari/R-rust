# GNU's as.hclust exactly — the identity for hclust input, the method
# dispatch otherwise.
as.hclust <- function(x, ...) UseMethod("as.hclust")
as.hclust.default <- function(x, ...) {
    if (inherits(x, "hclust")) x else stop("no as.hclust method for this class")
}

cophenetic <- function(x) UseMethod("cophenetic")
cophenetic.default <- function(x) {
    x <- as.hclust(x)
    n <- length(x$order)
    members <- vector("list", n - 1L)
    out <- matrix(0, n, n)
    for (i in seq_len(n - 1L)) {
        a <- x$merge[i, 1L]
        b <- x$merge[i, 2L]
        left <- if (a < 0L) -a else members[[a]]
        right <- if (b < 0L) -b else members[[b]]
        members[[i]] <- c(left, right)
        for (j in left) for (k in right) {
            out[j, k] <- x$height[i]
            out[k, j] <- x$height[i]
        }
    }
    rownames(out) <- x$labels
    as.dist(out)
}


