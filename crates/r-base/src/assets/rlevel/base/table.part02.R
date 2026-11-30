## GNU's margin.table exactly — the apply-sum arrangement riding dim
## reattachment exactly as the arrangement arranges.
margin.table <- function(x, margin = NULL) {
    if (!is.array(x))
        stop("'x' is not an array")
    if (length(margin)) {
        z <- apply(x, margin, sum)
        dim(z) <- dim(x)[margin]
        z
    } else {
        sum(x)
    }
}

