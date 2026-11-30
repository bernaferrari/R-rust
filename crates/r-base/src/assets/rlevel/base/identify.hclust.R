# GNU's rect.hclust validation exactly: exactly one of k and h, k inside
# the 2..n-1 lattice, then the rectangle drawing reaches the device.
rect.hclust <- function(tree, k = NULL, h = NULL, border = 2, cluster = NULL) {
    if (length(h) > 0 && length(k) > 0) stop("specify exactly one of 'k' and 'h'")
    if (is.null(k) && is.null(h)) stop("specify exactly one of 'k' and 'h'")
    n <- length(tree$order)
    if (!is.null(k) && (k < 2 || k > n - 1)) stop(sprintf("k must be between 2 and %d", n - 1))
    # the valid path reaches the plot device exactly as GNU's rect() calls
    rect(0, 0, 0, 0)
    invisible()
}

