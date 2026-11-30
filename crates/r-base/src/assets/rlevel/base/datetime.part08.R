## GNU's as.character.POSIXt exactly — the midnight lattice riding the
## format arrangement exactly as the methods arrange.
as.character.POSIXt <- function(x, ...) {
    format(x, ...)
}

## GNU's diff.POSIXt exactly — successive differences riding the
## difftime arrangement exactly as the method arranges.
diff.POSIXt <- function(x, lag = 1, differences = 1, ...) {
    ## GNU's arrangement exactly — POSIXlt converting through POSIXct
    ## before the numeric differencing exactly as the method arranges.
    if (inherits(x, "POSIXlt")) x <- as.POSIXct(x)
    r <- diff(as.numeric(x), lag = lag, differences = differences)
    ## GNU's units lattice exactly — day-scale differences converting
    ## exactly as the auto-units arrangement arranges.
    if (all(r %% 86400 == 0)) {
        structure(r / 86400, units = "days", class = "difftime")
    } else {
        structure(r, units = "secs", class = "difftime")
    }
}

