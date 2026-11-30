## GNU's cut.POSIXt exactly — datetimes binning into unit-aligned
## intervals exactly as the method arranges, the levels riding the
## interval-start character rendering exactly as the labels arrange.
cut.POSIXt <- function(x, breaks, start.on.monday = TRUE, right = FALSE, ...) {
    x <- as.POSIXct(x)
    lt <- as.POSIXlt(x)
    days <- floor(as.numeric(x) / 86400)
    yrs <- lt$year + 1900
    if (grepl("quarter", breaks)) {
        unit <- yrs * 4 + lt$mon %/% 3
        label <- function(u) sprintf("%04d-%02d-01", u %/% 4, (u %% 4) * 3 + 1)
    } else if (grepl("month", breaks)) {
        unit <- yrs * 12 + lt$mon
        label <- function(u) sprintf("%04d-%02d-01", u %/% 12, u %% 12 + 1)
    } else if (grepl("year", breaks)) {
        unit <- yrs
        label <- function(u) sprintf("%04d-01-01", u)
    } else if (grepl("week", breaks)) {
        wday <- (days + 4) %% 7
        shift <- if (start.on.monday) (wday - 1) %% 7 else wday
        unit <- (days - shift) %/% 7
        label <- function(u) format(structure(as.double(u * 7), class = "Date"), "%Y-%m-%d")
    } else {
        unit <- days
        label <- function(u) format(structure(as.double(u), class = "Date"), "%Y-%m-%d")
    }
    rng <- seq(min(unit), max(unit))
    lev <- label(rng)
    vals <- label(unit)
    factor(vals, levels = lev)
}

