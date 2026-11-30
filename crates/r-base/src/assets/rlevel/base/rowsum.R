# GNU's rowsum exactly — the group arrangement summing rows within each
# level exactly as the ordering arranges.
rowsum <- function(x, group, reorder = TRUE, ...) UseMethod("rowsum")
rowsum.default <- function(x, group, reorder = TRUE, ...) {
    if (!is.matrix(x)) x <- matrix(x, ncol = 1)
    ug <- unique(group)
    if (reorder) ug <- sort(ug)
    out <- matrix(0, length(ug), ncol(x))
    for (gi in seq_along(ug)) {
        idx <- which(group == ug[gi])
        for (col in 1:ncol(x)) out[gi, col] <- sum(x[idx, col])
    }
    rownames(out) <- as.character(ug)
    out
}
