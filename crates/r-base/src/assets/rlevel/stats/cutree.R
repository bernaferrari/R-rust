# GNU's cutree exactly as the tree-cutting arrangement arranges — the first
# n-k merges performed, union-find answering each leaf's component.
cutree <- function(tree, k = NULL, h = NULL) {
    if (is.null(n1 <- nrow(tree$merge)) || n1 < 1)
        stop("invalid 'tree' ('merge' component)")
    n <- n1 + 1L
    if (is.null(k) && is.null(h))
        stop("either 'k' or 'h' must be specified")
    if (is.null(k)) {
        if (is.unsorted(tree$height))
            stop("the 'height' component of 'tree' is not sorted (increasingly)")
        k <- n + 1L - apply(outer(c(tree$height, Inf), h, `>`), 2, which.max)
    } else {
        k <- as.integer(k)
        if (min(k) < 1 || max(k) > n)
            stop(gettextf("elements of 'k' must be between 1 and %d", n), domain = NA)
    }
    merge <- tree$merge
    cut_one <- function(kk) {
        nm <- n - kk
        # node ids: leaves 1..n, merge row i rides node n+i exactly as the
        # union-find arrangement arranges.
        parent <- seq_len(n + n1)
        find <- function(x) {
            r <- x
            while (parent[r] != r) r <- parent[r]
            # path compression arranged iteratively
            while (parent[x] != r) {
                nxt <- parent[x]
                parent[x] <<- r
                x <- nxt
            }
            r
        }
        if (nm >= 1) {
            for (i in seq_len(nm)) {
                for (v in merge[i, ]) {
                    child <- if (v < 0) -v else n + v
                    parent[find(child)] <- find(n + i)
                }
            }
        }
        # each leaf's component root answered as the merge node's group, or
        # the leaf itself when unmerged — relabelled densely in first-
        # appearance order exactly as GNU's arrangement arranges.
        roots <- vapply(seq_len(n), function(j) find(j), 0)
        uniq <- unique(roots)
        match(roots, uniq)
    }
    if (length(k) == 1L) {
        ans <- setNames(as.vector(cut_one(k)), tree$labels)
    } else {
        cols <- lapply(k, cut_one)
        ans <- do.call(cbind, cols)
        colnames(ans) <- if (!is.null(h)) h else k
        rownames(ans) <- tree$labels
    }
    ans
}

