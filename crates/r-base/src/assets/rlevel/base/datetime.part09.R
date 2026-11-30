## GNU's c.POSIXct exactly — inputs converting through as.POSIXct, the
## tzone riding only when every input shares it exactly as the lattice.
c.POSIXct <- function(..., recursive = FALSE) {
    xs <- lapply(list(...), function(e) unclass(as.POSIXct(e)))
    tzones <- lapply(list(...), function(e) attr(as.POSIXct(e), "tzone"))
    utz <- unique(unlist(tzones))
    tz <- if (length(utz) == 1) utz else ""
    structure(c(unlist(xs)), class = c("POSIXct", "POSIXt"), tzone = if (is.null(tz)) "" else tz)
}
c.POSIXlt <- function(..., recursive = FALSE) {
    ## GNU's arrangement exactly — inputs converting through POSIXct,
    ## concatenating in the epoch lattice exactly as c.POSIXct arranges,
    ## the result converting back through as.POSIXlt exactly as GNU.
    x <- lapply(list(...), function(e) as.POSIXct(e))
    as.POSIXlt(do.call(c, x))
}

