## GNU's c.POSIXct exactly — inputs converting through as.POSIXct, the
## tzone riding only when every input shares it exactly as the lattice.
c.POSIXct <- function(..., recursive = FALSE) {
    x <- lapply(list(...), function(e) unclass(as.POSIXct(e)))
    tzones <- lapply(x, attr, "tzone")
    tz <- if(length(unique(tzones)) == 1L) tzones[[1L]] else NULL
    .POSIXct(c(unlist(x)), tz)
}
c.POSIXlt <- function(..., recursive = FALSE) {
    ## GNU's arrangement exactly — inputs converting through POSIXct,
    ## concatenating in the epoch lattice exactly as c.POSIXct arranges,
    ## the result converting back through as.POSIXlt exactly as GNU.
    x <- lapply(list(...), function(e) as.POSIXct(e))
    as.POSIXlt(do.call(c, x))
}

