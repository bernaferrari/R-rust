## GNU's cut.Date exactly as r-source src/library/base/R/dates.R —
## Date break vectors, numeric interval counts, and unit-string lattices
## all flow through GNU's real method rather than a string-only shortcut.
cut.Date <-
    function (x, breaks, labels = NULL, start.on.monday = TRUE,
              right = FALSE, ...)
{
    if(!inherits(x, "Date")) stop("'x' must be a date-time object")
    x <- as.Date(x)

    if (inherits(breaks, "Date")) {
        breaks <- sort(as.Date(breaks))
    } else if(is.numeric(breaks) && length(breaks) == 1L) {
        ## specified number of breaks
    } else if(is.character(breaks) && length(breaks) == 1L) {
        by2 <- strsplit(breaks, " ", fixed = TRUE)[[1L]]
        if(length(by2) > 2L || length(by2) < 1L)
            stop("invalid specification of 'breaks'")
        valid <-
            pmatch(by2[length(by2)],
                   c("days", "weeks", "months", "years", "quarters"))
        if(is.na(valid)) stop("invalid specification of 'breaks'")
        start <- as.POSIXlt(min(x, na.rm=TRUE))
        if(valid == 1L) incr <- 1L
        if(valid == 2L) {       # weeks
            start$mday <- start$mday - start$wday
            if(start.on.monday)
                start$mday <- start$mday + ifelse(start$wday > 0L, 1L, -6L)
            start$isdst <- -1L
            incr <- 7L
        }
        if(valid == 3L) {       # months
            start$mday <- 1L
            start$isdst <- -1L
            maxx <- max(x, na.rm = TRUE)
            end <- as.POSIXlt(maxx)
            step <- if(length(by2) == 2L) as.integer(by2[1L]) else 1L
            end <- as.POSIXlt(end + (31 * step * 86400))
            end$mday <- 1L
            end$isdst <- -1L
            breaks <- as.Date(seq(start, end, breaks))
            ## 31 days ahead could give an empty level, so
            lb <- length(breaks)
            if(maxx < breaks[lb-1]) breaks <- breaks[-lb]
        } else if(valid == 4L) {    # years
            start$mon <- 0L
            start$mday <- 1L
            start$isdst <- -1L
            maxx <- max(x, na.rm = TRUE)
            end <- as.POSIXlt(maxx)
            step <- if(length(by2) == 2L) as.integer(by2[1L]) else 1L
            end <- as.POSIXlt(end + (366 * step * 86400))
            end$mon <- 0L
            end$mday <- 1L
            end$isdst <- -1L
            breaks <- as.Date(seq(start, end, breaks))
            ## 366 days ahead could give an empty level, so
            lb <- length(breaks)
            if(maxx < breaks[lb-1]) breaks <- breaks[-lb]
        } else if(valid == 5L) {    # quarters
            qtr <- rep(c(0L, 3L, 6L, 9L), each = 3L)
            start$mon <- qtr[start$mon + 1L]
            start$mday <- 1L
            start$isdst <- -1L
            maxx <- max(x, na.rm = TRUE)
            end <- as.POSIXlt(maxx)
            step <- if(length(by2) == 2L) as.integer(by2[1L]) else 1L
            end <- as.POSIXlt(end + (93 * step * 86400))
            end$mon <- qtr[end$mon + 1L]
            end$mday <- 1L
            end$isdst <- -1L
            breaks <- as.Date(seq(start, end, paste(step * 3L, "months")))
            ## 93 days ahead could give an empty level, so
            lb <- length(breaks)
            if(maxx < breaks[lb-1]) breaks <- breaks[-lb]
        } else {
            start <- as.Date(start)
            if (length(by2) == 2L) incr <- incr * as.integer(by2[1L])
            maxx <- max(x, na.rm = TRUE)
            breaks <- seq(start, maxx + incr, breaks)
            breaks <- breaks[seq_len(1L+max(which(breaks <= maxx)))]
        }
    } else stop("invalid specification of 'breaks'")
    res <- cut(unclass(x), unclass(breaks), labels = labels,
               right = right, ...)
    if(is.null(labels)) {
        levels(res) <-
            as.character(if (is.numeric(breaks)) x[!duplicated(res)]
                         else breaks[-length(breaks)])
    }
    res
}

as.Date <- function(x, ...) UseMethod("as.Date")
as.Date.numeric <- function(x, origin, ...)
    if(missing(origin)) .Date(x) else as.Date(origin, ...) + x

as.Date.default <- function(x, ...)
{
    if(inherits(x, "Date"))
        x
    else if(is.null(x))
        .Date(numeric())
    else if(is.logical(x) && all(is.na(x)))
        .Date(as.numeric(x))
    else
        stop(gettextf("do not know how to convert '%s' to class %s",
                      deparse1(substitute(x)),
                      dQuote("Date")),
             domain = NA)
}

as.Date.factor <- function(x, ...) as.Date(as.character(x), ...)

as.Date.character <- function(x, format,
                              tryFormats = c("%Y-%m-%d", "%Y/%m/%d"),
                              optional = FALSE, ...)
{
    charToDate <- function(x) {
        is.na(x) <- !nzchar(x) # PR#17909
        xx <- x[1L]
        if(is.na(xx)) {
            j <- 1L
            while(is.na(xx) && (j <- j+1L) <= length(x)) xx <- x[j]
            if(is.na(xx)) f <- "%Y-%m-%d" # all NAs
        }
        if(is.na(xx))
            strptime(x, f)
        else {
            for(ff in tryFormats)
                if(!is.na(strptime(xx, ff, tz="GMT")))
                    return(strptime(x, ff))
            ## no success :
            if(optional)
                as.Date.character(rep.int(NA_character_, length(x)), "%Y-%m-%d")
            else stop("character string is not in a standard unambiguous format")
        }
    }
    res <- if(missing(format)) charToDate(x) else strptime(x, format, tz="GMT")
    as.Date(res)
}

as.Date.POSIXct <- function(x, tz = "UTC", ...) {
    if (tz %in% c("UTC", "GMT", "Etc/UTC", "Etc/GMT", "UTC0", "UTC+0", "UTC-0", "GMT0", "GMT+0", "GMT-0")) {
        return(structure(floor(as.numeric(x) / 86400), class = "Date", names = names(x)))
    }
    if (!nzchar(tz)) {
        tz <- Sys.timezone()
        if (is.na(tz) || !nzchar(tz)) tz <- "UTC"
    }
    out <- as.Date(format(x, "%Y-%m-%d", tz = tz))
    names(out) <- names(x)
    out
}
as.Date.POSIXlt <- function(x, ...) {
    ## GNU's POSIXlt2Date conversion: the broken-down civil fields
    ## normalize directly, never passing through the timezone-aware instant
    ## conversion. Month overflow first re-anchors the year/month lattice,
    ## then the one-based mday walks linearly into neighbouring months.
    lt <- balancePOSIXlt(as.POSIXlt(x))
    yy <- trunc(lt$year) + 1900
    mm <- trunc(lt$mon)
    dd <- trunc(lt$mday)
    total <- yy * 12 + mm
    ok <- is.finite(total) & is.finite(dd)
    ny <- ifelse(ok, total %/% 12, 1970)
    nm <- ifelse(ok, total %% 12 + 1, 1)
    ## POSIXlt2Date is a civil arithmetic conversion, not a character
    ## round-trip: signed and wider-than-four-digit years are valid here
    ## even though as.Date.character deliberately rejects their ambiguous
    ## textual form. datetime.R's proleptic civil helper supplies GNU's
    ## epoch-day lattice exactly.
    first <- vapply(seq_along(ny), function(i) {
        if (ok[i]) .rportDaysFromCivil(ny[i], nm[i], 1) else NA_real_
    }, numeric(1))
    out <- first + dd - 1
    bad <- !ok
    out[bad] <- NA_real_
    special <- !is.finite(lt$sec)
    out[special] <- lt$sec[special]
    out <- structure(out, class = "Date")
    names(out) <- names(x)
    out
}

Summary.Date <- function(..., na.rm = FALSE, finite = FALSE)
{
    ok <- switch(.Generic, max = , min = , range = TRUE, FALSE)
    if (!ok) stop(gettextf("%s not defined for \"Date\" objects", .Generic),
                  domain = NA)
    args <- list(...)
    uargs <- lapply(args, unclass)
    if (.Generic == "range" && isTRUE(finite)) {
        uargs <- lapply(uargs, function(z) z[is.finite(z)])
        na.rm <- TRUE
    }
    val <- do.call(.Generic, c(uargs, list(na.rm = na.rm)))
    .Date(val, oldClass(args[[1L]]))
}

rep.Date <- function(x, ...)
    .Date(rep(unclass(x), ...), oldClass(x))

`length<-.Date` <- function(x, value) {
    cl <- oldClass(x)
    y <- unclass(x)
    length(y) <- value
    .Date(y, cl)
}

range.Date <- function(..., na.rm = FALSE, finite = FALSE)
    .rangeNum(..., na.rm = na.rm, finite = finite, isNumeric = function(.) TRUE)

