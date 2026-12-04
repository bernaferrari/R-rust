## GNU's as.character.POSIXt exactly — the midnight lattice riding the
## format arrangement exactly as the methods arrange.
as.character.POSIXt <- function(x, ...) {
    format(x, ...)
}

## GNU's diff.POSIXt exactly — POSIXlt converting through POSIXct, then
## successive datetime subtraction carrying the Ops.difftime result. The
## NA lattice is the subtraction lattice; unlike a numeric modulo probe it
## never collapses missing differences into a scalar truth test.
diff.POSIXt <- function (x, lag = 1L, differences = 1L, ...)
{
    if (length(lag) != 1L || length(differences) > 1L || lag < 1L || differences < 1L)
        stop("'lag' and 'differences' must be integers >= 1")
    r <- if(inherits(x, "POSIXlt")) as.POSIXct(x) else x
    i1 <- -seq_len(lag)
    if (is.matrix(x))
        for (i in seq_len(differences))
            r <- r[i1, , drop = FALSE] -
                r[seq_len(max(nrow(r) - lag, 0L)), , drop = FALSE]
    else
        for (i in seq_len(differences))
            r <- r[i1] - `length<-`(r, max(length(r) - lag, 0L))
    dots <- list(...)
    if("units" %in% names(dots) && dots$units != "auto")
        units(r) <- match.arg(dots$units, choices = setdiff(eval(formals(difftime)$units), "auto"))
    r
}

