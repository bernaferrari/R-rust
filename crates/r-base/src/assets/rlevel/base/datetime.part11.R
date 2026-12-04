## GNU's cut.POSIXt exactly — datetimes binning into unit-aligned
## intervals exactly as the method arranges, the levels riding the
## interval-start character rendering exactly as the labels arrange.
cut.POSIXt <- function(x, breaks, start.on.monday = TRUE, right = FALSE, ...) {
    x <- as.POSIXct(x)
    lt <- as.POSIXlt(x)
    days <- floor(as.numeric(x) / 86400)
    yrs <- lt$year + 1900
    parts <- strsplit(breaks, " ", fixed = TRUE)[[1L]]
    step <- if (length(parts) == 2L) as.integer(parts[1L]) else 1L
    bin_step <- 1L
    if (grepl("quarter", breaks)) {
        unit <- yrs * 4 + lt$mon %/% 3
        label <- function(u) sprintf("%04d-%02d-01", u %/% 4, (u %% 4) * 3 + 1)
    } else if (grepl("month", breaks)) {
        unit <- yrs * 12 + lt$mon
        base_unit <- min(unit)
        unit <- base_unit + ((unit - base_unit) %/% step) * step
        bin_step <- step
        label <- function(u) sprintf("%04d-%02d-01", u %/% 12, u %% 12 + 1)
    } else if (grepl("year", breaks)) {
        unit <- yrs
        base_unit <- min(unit)
        unit <- base_unit + ((unit - base_unit) %/% step) * step
        bin_step <- step
        label <- function(u) sprintf("%04d-01-01", u)
    } else if (grepl("week", breaks)) {
        wday <- (days + 4) %% 7
        shift <- if (start.on.monday) (wday - 1) %% 7 else wday
        ## The week bin is the actual week-start day number exactly as
        ## GNU's seq-of-breaks lattice arranges — dividing by seven
        ## would re-anchor every bin to the Thursday epoch multiples.
        unit <- days - shift
        bin_step <- 7L * step
        label <- function(u) format(structure(as.double(u), class = "Date"), "%Y-%m-%d")
    } else {
        unit <- days
        label <- function(u) format(structure(as.double(u), class = "Date"), "%Y-%m-%d")
    }
    rng <- seq(min(unit), max(unit), by = bin_step)
    lev <- label(rng)
    vals <- label(unit)
    factor(vals, levels = lev)
}

