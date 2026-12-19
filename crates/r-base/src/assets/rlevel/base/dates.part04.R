# GNU's Date Math lattice exactly — every ordinary Math member errors
# unless a more specific method (round/trunc below) wins the dispatch.
Math.Date <- function (x, ...)
    stop(gettextf("%s not defined for \"Date\" objects", .Generic),
         domain = NA)

## GNU's Date extraction methods exactly as dates.R arranges — ordinary
## extraction drops the class in the primitive fallback, then the method
## re-wraps the result in the source object's class vector.
`[.Date` <- function(x, ..., drop = TRUE)
{
    .Date(NextMethod("["), oldClass(x))
}

`[[.Date` <- function(x, ..., drop = TRUE)
{
    .Date(NextMethod("[["), oldClass(x))
}

## These only make sense for negative digits, but still ...
round.Date <- function(x, ...)
{
    .Date(NextMethod(), oldClass(x))
}

## must avoid truncating forwards dates prior to 1970-01-01.
trunc.Date <- function(x, units = c("secs", "mins", "hours", "days", "months", "years"), ...)
{
    units <- match.arg(units)
    if (units == "months" || units == "years")
        as.Date(trunc.POSIXt(x, units, ...))
    else
        round(x - 0.4999999)
}

is.numeric.Date <- function(x) FALSE
xtfrm.Date <- function(x) as.numeric(x)

## Added in 3.5.0.

.Date <- function(xx, cl = "Date") `class<-`(xx, cl)

`[<-.Date` <- function(x, ..., value) {
    if (!length(value))
        return(x)
    value <- unclass(as.Date(value))
    .Date(NextMethod(.Generic), oldClass(x))
}

Ops.Date <- function(e1, e2) {
    if (nargs() == 1L)
        stop(gettextf("unary %s not defined for \"Date\" objects",
            .Generic), domain = NA)
    boolean <- switch(.Generic, `<` = , `>` = , `==` = , `!=` = ,
        `<=` = , `>=` = TRUE, FALSE)
    if (!boolean)
        stop(gettextf("%s not defined for \"Date\" objects",
            .Generic), domain = NA)
    if (is.character(e1))
        e1 <- as.Date(e1)
    if (is.character(e2))
        e2 <- as.Date(e2)
    NextMethod(.Generic)
}

`+.Date` <- function(e1, e2) {
    coerceTimeUnit <- function(x) as.vector(round(switch(attr(x,
        "units"), secs = x / 86400, mins = x / 1440, hours = x / 24,
        days = x, weeks = 7 * x)))
    if (nargs() == 1L)
        return(e1)
    if (inherits(e1, "Date") && inherits(e2, "Date"))
        stop("binary + is not defined for \"Date\" objects")
    if (inherits(e1, "difftime"))
        e1 <- coerceTimeUnit(e1)
    if (inherits(e2, "difftime"))
        e2 <- coerceTimeUnit(e2)
    .Date(unclass(e1) + unclass(e2))
}

`-.Date` <- function(e1, e2) {
    coerceTimeUnit <- function(x) as.vector(round(switch(attr(x,
        "units"), secs = x / 86400, mins = x / 1440, hours = x / 24,
        days = x, weeks = 7 * x)))
    if (!inherits(e1, "Date"))
        stop("can only subtract from \"Date\" objects")
    if (nargs() == 1L)
        stop("unary - is not defined for \"Date\" objects")
    if (inherits(e2, "Date"))
        return(difftime(e1, e2, units = "days"))
    if (inherits(e2, "difftime"))
        e2 <- coerceTimeUnit(e2)
    if (!is.null(attr(e2, "class")))
        stop("can only subtract numbers from \"Date\" objects")
    .Date(unclass(as.Date(e1)) - e2)
}
