# GNU's ISOdatetime/ISOdate exactly as the strptime arrangement composes.
ISOdatetime <- function(year, month, day, hour, min, sec, tz = "") {
    x <- paste(year, month, day, hour, min, sec, sep = "-")
    as.POSIXct(strptime(x, "%Y-%m-%d-%H-%M-%S", tz = tz), tz = tz)
}
ISOdate <- function(year, month, day, hour = 12, min = 0, sec = 0, tz = "GMT") {
    ISOdatetime(year, month, day, hour, min, sec, tz)
}


# GNU's trunc.POSIXt exactly as the component zeroing arranges: the smaller
# fields drop below the truncation unit.
trunc.POSIXt <- function(x, units = c("secs", "mins", "hours", "days"), ...) {
    units <- match.arg(units)
    x <- as.POSIXlt(x)
    if (units == "days") {
        x$hour <- x$hour * 0
        x$min <- x$min * 0
        x$sec <- x$sec * 0
    } else if (units == "hours") {
        x$min <- x$min * 0
        x$sec <- x$sec * 0
    } else if (units == "mins") {
        x$sec <- x$sec * 0
    }
    x
}

# GNU's round.POSIXt exactly as the half-unit shifting arranges: exact
# halves round upward.
round.POSIXt <- function(x, units = c("secs", "mins", "hours", "days"), ...) {
    units <- match.arg(units)
    half <- switch(units, secs = 0.5, mins = 30, hours = 1800, days = 43200)
    ct <- as.numeric(as.POSIXct(x)) + half
    lt <- as.POSIXlt(ct, tz = "GMT")
    trunc.POSIXt(lt, units)
}

