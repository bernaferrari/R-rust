## GNU's diff.Date exactly — successive Date subtraction riding the
## Ops.Date/difftime lattice, with the optional non-auto units conversion
## applied through units<-.difftime exactly as the method arranges.
diff.Date <- function (x, lag = 1L, differences = 1L, ...)
{
    if (length(lag) != 1L || length(differences) > 1L || lag < 1L || differences < 1L)
        stop("'lag' and 'differences' must be integers >= 1")
    i1 <- -seq_len(lag)
    if (is.matrix(x))
        for (i in seq_len(differences))
            x <- x[i1, , drop = FALSE] -
                x[seq_len(max(nrow(x) - lag, 0L)), , drop = FALSE]
    else
        for (i in seq_len(differences))
            x <- x[i1] - `length<-`(x, max(length(x) - lag, 0L))
    if ("units" %in% ...names() && (dunits <- list(...)$units) != "auto")
        units(x) <- match.arg(dunits, choices = setdiff(eval(formals(difftime)$units), "auto"))
    x
}

