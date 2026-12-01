# GNU's dendrapply exactly — the post-order recursion applying FUN to
# each node after its children.
dendrapply <- function(X, FUN, ...) {
    if (!inherits(X, "dendrogram")) stop("'X' is not a dendrogram")
    if (!is.leaf(X)) {
        X <- lapply(X, function(node) dendrapply(node, FUN, ...))
        class(X) <- "dendrogram"
    }
    FUN(X, ...)
}

