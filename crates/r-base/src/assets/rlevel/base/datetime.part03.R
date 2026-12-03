# GNU's .difftime constructor exactly — the classed seconds lattice
.difftime <- function(x, units) structure(x, class = "difftime", units = units)

# GNU's difftime exactly — the POSIXct difference with the auto-units
# magnitude rule.
difftime <- function(time1, time2, tz,
                     units = c("auto", "secs", "mins", "hours", "days", "weeks")) {
    if (missing(tz)) {
        time1 <- as.POSIXct(time1)
        time2 <- as.POSIXct(time2)
    } else {
        time1 <- as.POSIXct(time1, tz = tz)
        time2 <- as.POSIXct(time2, tz = tz)
    }
    z <- unclass(time1) - unclass(time2)
    units <- match.arg(units, c("auto", "secs", "mins", "hours", "days", "weeks"))
    if (units == "auto") {
        units <- if (all(is.na(z))) "secs"
        else {
            zz <- min(abs(z), na.rm = TRUE)
            if (!is.finite(zz) || zz < 60) "secs"
            else if (zz < 3600) "mins"
            else if (zz < 86400) "hours"
            else "days"
        }
    }
    switch(units,
           "secs" = .difftime(z, units = "secs"),
           "mins" = .difftime(z / 60, units = "mins"),
           "hours" = .difftime(z / 3600, units = "hours"),
           "days" = .difftime(z / 86400, units = "days"),
           "weeks" = .difftime(z / (7 * 86400), units = "weeks"))
}

# GNU's as.difftime exactly — the numeric path requiring explicit units.
as.difftime <- function(tim, format = "%X", units = "auto", tz = "UTC") {
    if (inherits(tim, "difftime")) return(tim)
    if (!is.numeric(tim)) stop("'tim' is not character or numeric")
    nms <- names(tim)
    tim <- as.double(tim)
    names(tim) <- nms
    if (units == "auto") stop("need explicit units for numeric conversion")
    if (!(units %in% c("secs", "mins", "hours", "days", "weeks")))
        stop("invalid units specified")
    .difftime(tim, units = units)
}

# GNU's print.difftime exactly — an empty elapsed vector announces its
# class, arrays and multi-element vectors print their unclassed payload
# beneath the plural units header, and the scalar lattice reads as one
# "Time difference of" sentence.
print.difftime <- function(x, digits = getOption("digits"), ...)
{
    if(!length(x))
        cat(class(x)[1L], "of length 0\n")
    else if(is.array(x) || length(x) > 1L) {
        cat("Time differences in ", attr(x, "units"), "\n", sep = "")
        y <- unclass(x); attr(y, "units") <- NULL
        print(y, digits=digits, ...)
    }
    else
        cat("Time difference of ", format(unclass(x), digits = digits), " ",
            attr(x, "units"), "\n", sep = "")

    invisible(x)
}

# GNU's units accessor exactly.
units <- function(x) attr(x, "units")
`units<-` <- function(x, value) {
    attr(x, "units") <- value
    x
}

## "Math": some methods should work; the other ones are meaningless :
Math.difftime <- function (x, ...)
{
    switch(.Generic,
           "abs" =, "sign" =, "floor" =, "ceiling" =, "trunc" =,
           "round" =, "signif" = {
               units <- attr(x, "units")
               .difftime(NextMethod(), units)
           },
           ### otherwise :
           stop(gettextf("'%s' not defined for \"difftime\" objects", .Generic),
                domain = NA))
}


