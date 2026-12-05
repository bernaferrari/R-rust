## GNU's c.POSIXct exactly — inputs converting through as.POSIXct, the
## tzone riding only when every input shares it exactly as the lattice.
c.POSIXct <- function(..., recursive = FALSE) {
    x <- lapply(list(...), function(e) unclass(as.POSIXct(e)))
    tzones <- lapply(x, attr, "tzone")
    tz <- if(length(unique(tzones)) == 1L) tzones[[1L]] else NULL
    .POSIXct(c(unlist(x)), tz)
}
c.POSIXlt <- function(..., recursive = FALSE) {
    x <- lapply(list(...), function(e)
                if(is.character(e) || is.factor(e)) as.POSIXlt(e) else e)
    s <- lapply(x, function(e) if(inherits(e, "POSIXlt")) e$sec - floor(e$sec))
    x <- lapply(x, function(e) {
        if(inherits(e, "POSIXlt")) e$sec <- floor(e$sec)
        as.POSIXct(e)
    })
    n <- lengths(x, use.names = FALSE)
    ct <- do.call(c.POSIXct, x)
    x <- as.POSIXlt(ct)
    for(i in seq_along(s)) if(length(si <- s[[i]]) != (ni <- n[[i]]))
        s[[i]] <- if(is.null(si)) double(ni) else rep_len(si, ni)
    s <- unlist(s, recursive = FALSE, use.names = FALSE)
    i <- which(is.finite(x$sec) & s != 0 & abs(unclass(ct)) < 2^53)
    if(length(i)) {
        bal <- attr(x, "balanced")
        x$sec[i] <- x$sec[i] + s[i]
        if(!is.null(bal)) attr(x, "balanced") <- bal
    }
    x
}

