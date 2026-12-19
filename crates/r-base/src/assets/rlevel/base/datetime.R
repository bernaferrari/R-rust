mean.POSIXct <- function(x, ...) {
    tz <- attr(x, "tzone")
    ans <- structure(mean(unclass(x), ...), class = c("POSIXct", "POSIXt"))
    if (!is.null(tz)) attr(ans, "tzone") <- tz
    ans
}
mean.POSIXlt <- function(x, ...) {
    ct <- mean(as.numeric(as.POSIXct(x)), ...)
    as.POSIXlt(ct, tz = "GMT")
}

# GNU's julian exactly as the origin-difference difftime arranges.
julian <- function(x, origin = as.Date("1970-01-01"), ...) UseMethod("julian")
julian.default <- function(x, origin = as.Date("1970-01-01"), ...) {
    structure(as.numeric(x) - as.numeric(origin), class = "difftime", units = "days", origin = origin)
}
julian.POSIXt <- function(x, origin = as.POSIXct("1970-01-01", tz = "GMT"), ...) {
    structure((as.numeric(x) - as.numeric(origin)) / 86400, class = "difftime", units = "days", origin = origin)
}


# GNU's .POSIXct exactly — the numeric vector classed with its timezone
# exactly as the constructor lattice arranges.
.POSIXct <- function(xx, tz = NULL, cl = c("POSIXct", "POSIXt")) {
    class(xx) <- cl
    attr(xx, "tzone") <- tz
    xx
}

## GNU's extraction methods exactly as datetime.R arranges — subsetting
## carries the class vector and tzone through the underlying numeric
## extraction, including the single-bracket scalar lattice.
`[.POSIXct` <-
function(x, ..., drop = TRUE)
    .POSIXct(NextMethod("["), attr(x, "tzone"), oldClass(x))

`[[.POSIXct` <-
function(x, ..., drop = TRUE)
    .POSIXct(NextMethod("[["), attr(x, "tzone"), oldClass(x))

`[<-.POSIXct` <-
function(x, ..., value) {
    if(!length(value)) return(x)
    value <- unclass(as.POSIXct(value))
    .POSIXct(NextMethod(.Generic), attr(x, "tzone"), oldClass(x))
}

.check_tzones <- function(...)
{
    tz1 <- function(x) {
        tz <- attr(x, "tzone")
        if (length(tz)) tz[1L] else ""
    }
    tzs <- unique(vapply(list(...), tz1, ""))
    tzs <- tzs[nzchar(tzs)]
    if(length(tzs) > 1L)
        warning("'tzone' attributes are inconsistent")
    if(length(tzs)) tzs[1L] else NULL
}

`+.POSIXt` <- function(e1, e2)
{
    coerceTimeUnit <- function(x)
        as.vector(switch(attr(x, "units"),
                         secs = x, mins = 60*x, hours = 60*60*x,
                         days = 60*60*24*x, weeks = 60*60*24*7*x))
    if (nargs() == 1L) return(e1)
    if (inherits(e1, "POSIXt") && inherits(e2, "POSIXt"))
        stop("binary '+' is not defined for \"POSIXt\" objects")
    if (inherits(e1, "POSIXlt")) e1 <- as.POSIXct(e1)
    if (inherits(e2, "POSIXlt")) e2 <- as.POSIXct(e2)
    if (inherits(e1, "difftime")) e1 <- coerceTimeUnit(e1)
    if (inherits(e2, "difftime")) e2 <- coerceTimeUnit(e2)
    .POSIXct(unclass(e1) + unclass(e2), .check_tzones(e1, e2))
}

`-.POSIXt` <- function(e1, e2)
{
    coerceTimeUnit <- function(x)
        as.vector(switch(attr(x, "units"),
                         secs = x, mins = 60*x, hours = 60*60*x,
                         days = 60*60*24*x, weeks = 60*60*24*7*x))
    if (!inherits(e1, "POSIXt"))
        stop("can only subtract from \"POSIXt\" objects")
    if (nargs() == 1L) stop("unary '-' is not defined for \"POSIXt\" objects")
    if (inherits(e2, "POSIXt")) return(difftime(e1, e2))
    if (inherits(e2, "difftime")) e2 <- coerceTimeUnit(e2)
    if (!is.null(attr(e2, "class")))
        stop("can only subtract numbers from \"POSIXt\" objects")
    e1 <- as.POSIXct(e1)
    .POSIXct(unclass(e1) - e2, attr(e1, "tzone"))
}

Ops.POSIXt <- function(e1, e2)
{
    if (nargs() == 1L)
        stop(gettextf("unary '%s' not defined for \"POSIXt\" objects",
                      .Generic), domain = NA)
    boolean <- switch(.Generic, "<" = , ">" = , "==" = ,
                      "!=" = , "<=" = , ">=" = TRUE, FALSE)
    if (!boolean)
        stop(gettextf("'%s' not defined for \"POSIXt\" objects", .Generic),
             domain = NA)
    if(inherits(e1, "POSIXlt") || is.character(e1)) e1 <- as.POSIXct(e1)
    if(inherits(e2, "POSIXlt") || is.character(e2)) e2 <- as.POSIXct(e2)
    .check_tzones(e1, e2)
    NextMethod(.Generic)
}

Summary.POSIXct <- function(..., na.rm = FALSE, finite = FALSE)
{
    ok <- switch(.Generic, max = , min = , range = TRUE, FALSE)
    if (!ok)
        stop(gettextf("'%s' not defined for \"POSIXt\" objects", .Generic),
             domain = NA)
    args <- list(...)
    tz <- do.call(.check_tzones, args)
    uargs <- lapply(args, unclass)
    if (.Generic == "range" && isTRUE(finite)) {
        uargs <- lapply(uargs, function(z) z[is.finite(z)])
        na.rm <- TRUE
    }
    val <- do.call(.Generic, c(uargs, list(na.rm = na.rm)))
    .POSIXct(val, tz = tz, cl = oldClass(args[[1L]]))
}

Summary.POSIXlt <- function(..., na.rm = FALSE, finite = FALSE)
{
    ok <- switch(.Generic, max = , min = , range = TRUE, FALSE)
    if (!ok)
        stop(gettextf("'%s' not defined for \"POSIXt\" objects", .Generic),
             domain = NA)
    args <- list(...)
    tz <- do.call(.check_tzones, args)
    uargs <- lapply(args, function(z) unclass(as.POSIXct(z)))
    if (.Generic == "range" && isTRUE(finite)) {
        uargs <- lapply(uargs, function(z) z[is.finite(z)])
        na.rm <- TRUE
    }
    val <- do.call(.Generic, c(uargs, list(na.rm = na.rm)))
    as.POSIXlt(.POSIXct(val, tz))
}

## GNU's POSIXlt length lattice exactly as datetime.R arranges — POSIXlt
## is not primarily a list, but primarily an abstract vector of time
## stamps: the length methods measuring the time-point count through the
## component lattice rather than the component list itself.
length.POSIXlt <- function(x) max(lengths(unclass(x)))
## keep somewhat in sync with rep.POSIXlt  (further down)
`length<-.POSIXlt` <- function(x, value) {
    r <- lapply(unCfillPOSIXlt(x), `length<-`, value)
    class(r) <- oldClass(x)
    attr(r, "tzone"   ) <- attr(x, "tzone")# "balanced" vs "filled" :
    attr(r, "balanced") <- if(isTRUE(attr(x, "balanced")) && trunc(value) <= length(x)) TRUE else NA
    r
}

## Exists only to update|remove the "balanced" attribute, matching GNU base/R/datetime.R
`$<-.POSIXlt` <- function(x, name, value) {
    r <- unclass(x)
    r[[name]] <- value
    class(r) <- oldClass(x)
    attr(r, "tzone"   ) <- attr(x, "tzone")
    attr(r, "balanced") <- if(isTRUE(attr(x, "balanced")) &&
                              length(value) == length(x)) NA
    r
}

## GNU's names lattice exactly as datetime.R arranges — the time-point
## names riding the year component exactly as the lattice arranges.
names.POSIXlt <- function(x) names(x$year)

`names<-.POSIXlt` <-
function(x, value)
{
    if(length(yr <- x$year) < (n <- length(x))) # must recycle
        x$year <- rep_len(yr, n)
    names(x$year) <- value
    x
}

## GNU's .POSIXlt constructor exactly as datetime.R arranges — the
## class and tzone attributes landing without structure()'s copying.
.POSIXlt <- function(xx, tz = NULL, cl = c("POSIXlt", "POSIXt")) {
    class(xx) <- cl
    attr(xx, "tzone") <- tz
    xx
}

## GNU's rep.POSIXlt exactly as datetime.R arranges — repetition reading
## the filled component lattice, each component repeating through the
## primitive exactly as lapply arranges.
rep.POSIXlt <- function(x, ...) {
    cl <- oldClass(x)
    x <- unCfillPOSIXlt(x)
    r <- lapply(x, rep, ...)
    class(r) <- cl
    attr(r, "tzone") <- attr(x, "tzone")
    attr(r, "balanced") <- if (isTRUE(attr(x, "balanced"))) TRUE else NA
    r
}

## GNU's rep.POSIXct lattice exactly as datetime.R arranges — the instant
## vector repeating through the default arrangement, the class and tzone
## re-wrapping exactly as GNU's .POSIXct constructor arranges. GNU reaches
## the default through NextMethod(); the port reads the same lattice
## directly since the primitive dispatch carries no NextMethod extent.
rep.POSIXct <- function(x, ...) {
    cl <- oldClass(x)
    tz <- attr(x, "tzone")
    r <- rep(unclass(x), ...)
    class(r) <- cl
    attr(r, "tzone") <- tz
    r
}

# GNU's [.POSIXlt exactly — subsetting reading through every component
# exactly as the extraction method arranges.
# GNU's balance lattice exactly — unbalanced components recycle to the
# lattice length exactly as the conversion arrangement recycles them,
# the extraction reading the balanced lattice exactly as lapply arranges.
# GNU's balancePOSIXlt(x, fill.only = FALSE, classed = TRUE) exactly as
# src/main/datetime.c arranges: fast-returning already balanced (or filled
# when fill.only) objects, validating structure/types/tzone, recycling all
# components and names(x$year) to max component length, and when !fill.only
# normalizing civil fields and recomputing wday/yday.
balancePOSIXlt <- function(x, fill.only = FALSE, classed = TRUE) {
    fill.only <- as.logical(fill.only)[1L]
    if (is.na(fill.only)) stop("invalid 'fill.only' argument")
    classed <- as.logical(classed)[1L]
    if (is.na(classed)) stop("invalid 'classed' argument")

    bal <- attr(x, "balanced")
    is_bal <- isTRUE(bal)
    is_fill <- is.logical(bal) && length(bal) == 1L && is.na(bal)
    if (is_bal || (fill.only && is_fill)) {
        if (!classed) class(x) <- NULL
        return(x)
    }

    xc <- unclass(x)
    n_comp <- length(xc)
    if (!is.list(xc) || n_comp < 9L)
        stop('a valid "POSIXlt" object is a list of at least 9 elements')
    ltnames <- c("sec", "min", "hour", "mday", "mon", "year",
                 "wday", "yday", "isdst", "zone", "gmtoff")
    nms <- names(xc)
    if (length(nms) < 9L)
        stop('a valid "POSIXlt" object has names')
    n_check <- min(n_comp, 11L)
    for (k in seq_len(n_check)) {
        if (!identical(nms[k], ltnames[k]))
            stop(sprintf('a valid "POSIXlt" object has element %d with name \'%s\' which should be \'%s\'',
                         k, nms[k], ltnames[k]))
    }
    for (k in seq_len(min(9L, n_check))) {
        if (!is.numeric(xc[[k]]))
            stop(sprintf('a valid "POSIXlt" object has a numeric element %s', ltnames[k]))
    }
    if (n_check >= 10L && !is.character(xc[[10L]]))
        stop('a valid "POSIXlt" object has a character element zone')
    if (n_check >= 11L && !is.numeric(xc[[11L]]))
        stop('a valid "POSIXlt" object has a numeric element gmtoff')

    tz <- attr(x, "tzone")
    if (!is.null(tz)) {
        if (!is.character(tz))
            stop("invalid 'attr(x, \"tzone\")'")
        if (length(tz) != 1L && length(tz) != 3L)
            stop('attr(x, "tzone") should have length 1 or 3')
    }

    nm_year <- names(xc[[6L]])
    if (!is.double(xc[[1L]])) xc[[1L]] <- as.double(xc[[1L]])
    for (k in 2L:n_check) {
        if (k == 10L) next
        if (!is.integer(xc[[k]])) {
            coerced <- as.integer(xc[[k]])
            if (k == 6L && !is.null(nm_year)) names(coerced) <- nm_year
            xc[[k]] <- coerced
        }
    }

    nlen <- lengths(xc)
    n <- max(nlen)
    need_fill <- any(nlen != n)
    if (fill.only && !need_fill) {
        out <- xc
        attributes(out) <- attributes(x)
        attr(out, "balanced") <- NA
        if (!classed) class(out) <- NULL
        return(out)
    }

    if (!inherits(x, "POSIXlt"))
        stop('\'x\' is not a "POSIXlt"')
    if (n > 0L) {
        z <- which(nlen == 0L)
        if (length(z))
            stop(sprintf('zero-length component [[%d]] in non-empty "POSIXlt" structure', z[1L]))
    }

    set_nm <- (nlen[6L] < n || !fill.only) && !is.null(nm_year)

    if (fill.only) {
        out <- xc
        for (k in seq_len(n_comp)) {
            ni <- nlen[k]
            if (ni != n) {
                idx <- (seq_len(n) - 1L) %% ni + 1L
                out[[k]] <- xc[[k]][idx]
                if (k == 6L && set_nm) {
                    names(out[[6L]]) <- nm_year[(seq_len(n) - 1L) %% length(nm_year) + 1L]
                }
            }
        }
        attributes(out) <- attributes(x)
        if (!classed) class(out) <- NULL
        attr(out, "balanced") <- NA
        return(out)
    }

    have_10 <- n_comp >= 10L
    have_11 <- n_comp >= 11L
    sec <- numeric(n)
    min <- integer(n)
    hour <- integer(n)
    mday <- integer(n)
    mon <- integer(n)
    year <- integer(n)
    wday <- integer(n)
    yday <- integer(n)
    isdst <- integer(n)
    if (have_10) zone <- character(n)
    if (have_11) gmtoff <- integer(n)

    c_sec <- xc[[1L]]
    c_min <- xc[[2L]]
    c_hour <- xc[[3L]]
    c_mday <- xc[[4L]]
    c_mon <- xc[[5L]]
    c_year <- xc[[6L]]
    c_isdst <- xc[[9L]]
    if (have_10) c_zone <- xc[[10L]]
    if (have_11) c_gmtoff <- xc[[11L]]

    for (i in seq_len(n)) {
        s <- c_sec[(i - 1L) %% nlen[1L] + 1L]
        mi <- c_min[(i - 1L) %% nlen[2L] + 1L]
        hr <- c_hour[(i - 1L) %% nlen[3L] + 1L]
        md <- c_mday[(i - 1L) %% nlen[4L] + 1L]
        mo <- c_mon[(i - 1L) %% nlen[5L] + 1L]
        yr <- c_year[(i - 1L) %% nlen[6L] + 1L]
        isd <- c_isdst[(i - 1L) %% nlen[9L] + 1L]

        valid <- is.finite(s) && !is.na(mi) && !is.na(hr) &&
                 !is.na(md) && !is.na(mo) && !is.na(yr)
        if (valid) {
            fsecs <- floor(s)
            frac <- s - fsecs
            fixed <- .rportValidateTm(fsecs, mi, hr, md, mo, yr)
            if (!isTRUE(fixed$fatal)) {
                cy <- 1900 + fixed$year
                days <- .rportDaysFromCivil(cy, fixed$mon + 1, fixed$mday)
                jan1 <- .rportDaysFromCivil(cy, 1, 1)
                sec[i] <- fixed$sec + frac
                min[i] <- as.integer(fixed$min)
                hour[i] <- as.integer(fixed$hour)
                mday[i] <- as.integer(fixed$mday)
                mon[i] <- as.integer(fixed$mon)
                year[i] <- as.integer(fixed$year)
                wday[i] <- as.integer((days + 4) %% 7)
                yday[i] <- as.integer(days - jan1)
                isdst[i] <- isd
            } else {
                sec[i] <- s
                min[i] <- mi
                hour[i] <- hr
                mday[i] <- md
                mon[i] <- mo
                year[i] <- yr
                wday[i] <- xc[[7L]][(i - 1L) %% nlen[7L] + 1L]
                yday[i] <- xc[[8L]][(i - 1L) %% nlen[8L] + 1L]
                isdst[i] <- isd
            }
        } else {
            sec[i] <- if (is.finite(s)) NA_real_ else s
            min[i] <- NA_integer_
            hour[i] <- NA_integer_
            mday[i] <- NA_integer_
            mon[i] <- NA_integer_
            year[i] <- NA_integer_
            wday[i] <- NA_integer_
            yday[i] <- NA_integer_
            isdst[i] <- -1L
        }
        if (have_10) {
            zone[i] <- if (valid && !is.na(isd) && isd >= 0L)
                c_zone[(i - 1L) %% nlen[10L] + 1L]
            else ""
        }
        if (have_11) {
            gmtoff[i] <- if (valid) c_gmtoff[(i - 1L) %% nlen[11L] + 1L] else NA_integer_
        }
    }

    if (set_nm) {
        names(year) <- if (n > 0L) {
            nm_year[(seq_len(n) - 1L) %% length(nm_year) + 1L]
        } else character(0)
    }

    ans <- list(sec = sec, min = min, hour = hour, mday = mday, mon = mon,
                year = year, wday = wday, yday = yday, isdst = isdst)
    if (have_10) ans$zone <- zone
    if (have_11) ans$gmtoff <- gmtoff
    if (n_comp > 11L) {
        for (k in 12L:n_comp) ans[[k]] <- xc[[k]]
        names(ans) <- nms
    }
    if (classed) class(ans) <- c("POSIXlt", "POSIXt")
    if (!is.null(tz)) attr(ans, "tzone") <- tz
    attr(ans, "balanced") <- TRUE
    ans
}

.balancePOSIXlt <- function(x) {
    balancePOSIXlt(x, fill.only = TRUE, classed = TRUE)
}

`[.POSIXlt` <- function(x, i, j, drop = TRUE)
{
    if((mj <- missing(j)) & (mi <- missing(i)))
        return(x)
    if(!mj)
        if(!is.character(j) || (length(j) != 1L))
            stop("component subscript must be a character string")

    if(mi) # x[, ".."]
        unCfillPOSIXlt(x)[[j]]
    else {
        if(is.character(i))
            i <- match(i, names(x),
                       incomparables = c("", NA_character_))
        if(mj) # x[i]
            `attr<-`(.POSIXlt(lapply(unCfillPOSIXlt(x), `[`, i, drop = drop),
                              attr(x, "tzone"), oldClass(x)),
                     "balanced", if(isTRUE(attr(x, "balanced")) && !anyNA(seq_along(x)[i])) TRUE else NA)
        else # x[i, j]
            unCfillPOSIXlt(x)[[j]][i]
    }
}

`[[.POSIXlt` <- function(x, i, drop = TRUE)
{
    if(!missing(i) && is.character(i)) {
        idx <- match(i, names(x), incomparables = c("", NA_character_))
        if (length(i) == 1L && is.na(idx) && i %in% names(unclass(x)))
            stop(sprintf(
                'No element named "%s" found in x, did you mean x[, "%s"] instead?', i, i))
        i <- idx
    }
    `attr<-`(.POSIXlt(lapply(unCfillPOSIXlt(x), `[[`, i, drop = drop),
                      attr(x, "tzone"), oldClass(x)),
             "balanced", if(isTRUE(attr(x, "balanced"))) TRUE else NA)
}

`[<-.POSIXlt` <- function(x, i, j, value)
{
    if(!(mj <- missing(j)))
        if(!is.character(j) || (length(j) != 1L))
            stop("component subscript must be a character string")

    if(!length(value))
        return(x)
    if((mi <- missing(i)) && mj)
        return(as.POSIXlt(value))

    cl <- oldClass(x)
    x <- unCfillPOSIXlt(x)

    if(mi) { ## x[, ".."] <- v
        x[[j]] <- value
    } else {
        ici <- is.character(i)
        nms <- names(x$year)
        if(mj) {
            tz1 <- function(z) {
                t <- attr(z, "tzone")
                if (length(t)) t[1L] else ""
            }
            tz <- tz1(x)
            if(is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
            if(inherits(value, "POSIXlt")) {
                if(tz1(value) == tz)
                    value <- unCfillPOSIXlt(value)
                else {
                    s <- value$sec
                    s <- s - (value$sec <- floor(s))
                    value <- as.POSIXct(value)
                    if(length(s) != (n <- length(value))) s <- rep_len(s, n)
                    s[abs(unclass(value)) >= 2^53] <- 0
                    value <- unclass(as.POSIXlt(value, tz = tz))
                    if(length(n <- which(is.finite(value$sec) & s != 0)))
                        value$sec[n] <- value$sec[n] + s[n]
                }
            } else value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
            if(ici) {
                for(n in names(x))
                    names(x[[n]]) <- nms
            }
            for(n in names(x))
                x[[n]][i] <- value[[n]]
        } else { # x[i, j] <- v
            if(ici) {
                names(x[[j]]) <- nms
            }
            x[[j]][i] <- value
        }
    }
    class(x) <- cl
    x
}

`[[<-.POSIXlt` <- function(x, i, value)
{
    cl <- oldClass(x)
    x <- unCfillPOSIXlt(x)

    if(!missing(i) && is.character(i)) {
        nms <- names(x$year)
        for(n in names(x))
            names(x[[n]]) <- nms
    }

    tz1 <- function(z) {
        t <- attr(z, "tzone")
        if (length(t)) t[1L] else ""
    }
    tz <- tz1(x)
    if(is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
    if(inherits(value, "POSIXlt")) {
        if(tz == tz1(value))
            value <- unCfillPOSIXlt(value)
        else {
            s <- value$sec
            s <- s - (value$sec <- floor(s))
            value <- unclass(as.POSIXlt(ctv <- as.POSIXct(value), tz = tz))
            if(is.finite(value$sec) && s != 0 && abs(unclass(ctv)) < 2^53)
                value$sec <- value$sec + s
        }
    } else value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
    for(n in names(x))
        x[[n]][[i]] <- value[[n]]

    class(x) <- cl
    x
}

as.data.frame.POSIXlt <- function(x, row.names = NULL, optional = FALSE, ...)
{
    value <- as.data.frame.vector(as.POSIXct(x), row.names, optional, ...)
    if (!optional)
        names(value) <- deparse1(substitute(x))
    value
}

# GNU's as.double.POSIXlt exactly — the numeric conversion reading
# through the ct lattice exactly as the method arranges.
as.double.POSIXlt <- function(x, ...) as.double(as.POSIXct(x))

.leap.seconds <- local({
    ls <- c("1972-6-30", "1972-12-31", "1973-12-31", "1974-12-31",
            "1975-12-31", "1976-12-31", "1977-12-31", "1978-12-31",
            "1979-12-31", "1981-6-30", "1982-6-30", "1983-6-30",
            "1985-6-30", "1987-12-31", "1989-12-31", "1990-12-31",
            "1992-6-30", "1993-6-30", "1994-6-30", "1995-12-31",
            "1997-6-30", "1998-12-31", "2005-12-31", "2008-12-31",
            "2012-6-30", "2015-6-30", "2016-12-31")
    ls <- strptime(paste(ls, "23:59:60"), "%Y-%m-%d %H:%M:%S", tz = "UTC")
    `attr<-`(as.POSIXct(ls), "tzone", NULL)
})

as.POSIXlt.POSIXct <- function(x, tz = "", ...)
{
    if((missing(tz) || is.null(tz)) &&
       !is.null(tzone <- attr(x, "tzone"))) tz <- tzone[1L]
    .Internal(as.POSIXlt(x, tz))
}

strptime <- function(x, format, tz = "") {
    ## must work correctly for  "Inf" or "-Inf"  in 'x'
    ## TODO efficiently: in C's in strptime_internal() in ../../../main/Rstrptime.h
    r <-
    .Internal(strptime(if(is.character(x)) x # not losing names(.) here
                       else if(is.object(x)) `names<-`(as.character(x), names(x))
                       else                  `storage.mode<-`(x, "character"),
                       format, tz))
    npI <- match(c("-Inf","Inf"), x, 0L)
    if(any(npI)) {
        if(npI[1L]) r[x == "-Inf"] <- as.POSIXlt.POSIXct(.POSIXct(-Inf))
        if(npI[2L]) r[x ==  "Inf"] <- as.POSIXlt.POSIXct(.POSIXct( Inf))
    }
    r
}

# Numeric offset carried by a zone abbreviation when POSIXlt's gmtoff is
# unknown exactly as strftime's zone lookup arranges. The portable lattice
# covers the US/EU seasonal abbreviations, UTC aliases and numeric ±HH
# abbreviations carried by the fixed Etc zones.
.rportZoneOffset <- function(zone) {
    if (is.na(zone) || !nzchar(zone)) return(0)
    if (zone == "EST") return(-18000)
    if (zone == "EDT") return(-14400)
    if (zone == "CET") return(3600)
    if (zone == "CEST") return(7200)
    if (zone %in% c("UTC", "GMT")) return(0)
    if (grepl("^[+-][0-9][0-9]$", zone)) {
        sign <- if (substr(zone, 1L, 1L) == "-") -1 else 1
        return(sign * as.numeric(substr(zone, 2L, 3L)) * 3600)
    }
    0
}

# GNU's format.POSIXct exactly — the instant converting through the lt
# lattice of the governing timezone exactly as the method arranges, the
# element names riding the output vector.
format.POSIXct <- function(x, format = "", tz = "", usetz = FALSE, ...)
{
    if(!inherits(x, "POSIXct")) stop("wrong class")
    ## NB identical(tz, "") is *NOT* the same as missing(tz)
    if(missing(tz) && !is.null(tzone <- attr(x, "tzone"))) tz <- tzone
    structure(format.POSIXlt(as.POSIXlt(x, tz), format, usetz, ...),
              names = names(x))
}

## --- GNU's strftime engine ---------------------------------------------
## The single-pass directive scanner transliterated from tzcode's
## strftime.c exactly as R's internal tzcode build arranges it: locale
## names read the C locale the pinned oracle runs in, compound directives
## expand recursively, unknown directives drop the percent exactly as the
## fall-through lattice arranges.

.rportStrftimeDayNames   <- c("Sunday", "Monday", "Tuesday", "Wednesday",
                              "Thursday", "Friday", "Saturday")
.rportStrftimeAbdayNames <- c("Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat")
.rportStrftimeMonNames   <- c("January", "February", "March", "April", "May",
                              "June", "July", "August", "September",
                              "October", "November", "December")
.rportStrftimeAbmonNames <- c("Jan", "Feb", "Mar", "Apr", "May", "Jun",
                              "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

# C's truncating division and remainder exactly as the tzcode arithmetic
# arranges — R's %/% and %% floor, C's / and % truncate toward zero.
.rportCdiv <- function(a, b) trunc(a / b)
.rportCrem <- function(a, b) a - b * trunc(a / b)

# tzcode's isleap exactly — the Gregorian rule with C's truncating modulo.
.rportIsLeap <- function(year) {
    (.rportCrem(year, 4) == 0 && .rportCrem(year, 100) != 0) || .rportCrem(year, 400) == 0
}
.rportIsLeapSum <- function(a, b) .rportIsLeap(.rportCrem(a, 400) + .rportCrem(b, 400))

# Howard Hinnant's days-from-civil exactly as the civil lattice arranges —
# floored era division matching the proleptic Gregorian day count.
.rportDaysFromCivil <- function(year, month, day) {
    y <- if (month <= 2) year - 1 else year
    era <- y %/% 400
    yoe <- y - era * 400
    mp <- (month + 9) %% 12
    doy <- (153 * mp + 2) %/% 5 + day - 1
    doe <- yoe * 365 + yoe %/% 4 - yoe %/% 100 + doy
    era * 146097 + doe - 719468
}

# The unclamped civil reading interpreted as UTC seconds exactly as
# POSIXlt's mktime lattice arranges — month overflow re-anchoring the
# year, the one-based month day walking linearly into neighbouring months.
.rportNaiveCivil <- function(sec, min, hour, mday, mon, year) {
    total_months <- (year + 1900) * 12 + mon
    yr <- total_months %/% 12
    mon0 <- total_months %% 12
    month_start <- .rportDaysFromCivil(yr, mon0 + 1, 1)
    days <- month_start + mday - 1
    days * 86400 + hour * 3600 + min * 60 + sec
}

# GNU's validate_tm exactly — out-of-range integer civil fields normalizing
# in place rather than clamping, mday spinners walking the month lattice,
# only an outrageous mday failing fatally. wday, yday and isdst never
# participate: they print verbatim exactly as the formatter arranges.
.rportValidateTm <- function(sec, min, hour, mday, mon, year) {
    month_days <- c(31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
    dim_of <- function(mon, yr) {
        if (mon == 1 && .rportIsLeap(1900 + yr)) 29 else month_days[mon + 1]
    }
    if (sec < 0 || sec > 60) {
        tmp <- .rportCdiv(sec, 60)
        sec <- sec - 60 * tmp
        min <- min + tmp
        if (sec < 0) { sec <- sec + 60; min <- min - 1 }
    }
    if (min < 0 || min > 59) {
        tmp <- .rportCdiv(min, 60)
        min <- min - 60 * tmp
        hour <- hour + tmp
        if (min < 0) { min <- min + 60; hour <- hour - 1 }
    }
    if (hour == 24 && min == 0 && sec == 0) {
        hour <- 0
        mday <- mday + 1
        if (mon >= 0 && mon <= 11) {
            if (mday > dim_of(mon, year)) {
                mon <- mon + 1
                mday <- 1
                if (mon == 12) { year <- year + 1; mon <- 0 }
            }
        }
    } else if (hour < 0 || hour > 23) {
        tmp <- .rportCdiv(hour, 24)
        hour <- hour - 24 * tmp
        mday <- mday + tmp
        if (hour < 0) { hour <- hour + 24; mday <- mday - 1 }
    }
    if (mon < 0 || mon > 11) {
        tmp <- .rportCdiv(mon, 12)
        mon <- mon - 12 * tmp
        year <- year + tmp
        if (mon < 0) { mon <- mon + 12; year <- year - 1 }
    }
    if (mday < -1000000 || mday > 1000000) return(list(fatal = TRUE))
    if (abs(mday) > 366) {
        while (mon > 0) {
            mon <- mon - 1
            mday <- mday + dim_of(mon, year)
        }
        while (mday < 1) {
            year <- year - 1
            mday <- mday + 365 + if (.rportIsLeap(1900 + year)) 1 else 0
        }
        while (mday > (tmp <- 365 + if (.rportIsLeap(1900 + year)) 1 else 0)) {
            mday <- mday - tmp
            year <- year + 1
        }
    }
    while (mday < 1) {
        mon <- mon - 1
        if (mon < 0) { mon <- mon + 12; year <- year - 1 }
        mday <- mday + dim_of(mon, year)
    }
    while (mday > (tmp <- dim_of(mon, year))) {
        mon <- mon + 1
        if (mon > 11) { mon <- mon - 12; year <- year + 1 }
        mday <- mday - tmp
    }
    list(sec = sec, min = min, hour = hour, mday = mday, mon = mon,
         year = year, fatal = FALSE)
}

# tzcode's ISO-8601 week lattice exactly — the year boundary walking the
# leap arrangement until the week settles inside one ISO year.
.rportIsoWeek <- function(year1900, yday, wday) {
    year <- year1900
    base <- 1900
    repeat {
        len <- if (.rportIsLeapSum(year, base)) 366 else 365
        bot <- .rportCrem(yday + 11 - wday, 7) - 3
        top <- bot - .rportCrem(len, 7)
        if (top < -3) top <- top + 7
        top <- top + len
        if (yday >= top) {
            base <- base + 1
            w <- 1
            break
        }
        if (yday >= bot) {
            w <- 1 + .rportCdiv(yday - bot, 7)
            break
        }
        base <- base - 1
        yday <- yday + if (.rportIsLeapSum(year, base)) 366 else 365
    }
    list(w = w, year = year, base = base)
}

# tzcode's _yconv exactly — the lead/trail century decomposition rendering
# the concatenation identity of %C with %y, including the -0 quirk.
.rportYconv <- function(a, b, convert_top, convert_yy) {
    trail <- .rportCrem(a, 100) + .rportCrem(b, 100)
    lead <- .rportCdiv(a, 100) + .rportCdiv(b, 100) + .rportCdiv(trail, 100)
    trail <- .rportCrem(trail, 100)
    if (trail < 0 && lead > 0) {
        trail <- trail + 100
        lead <- lead - 1
    } else if (lead < 0 && trail > 0) {
        trail <- trail - 100
        lead <- lead + 1
    }
    out <- ""
    if (convert_top) {
        if (lead == 0 && trail < 0) out <- paste0(out, "-0")
        else out <- paste0(out, sprintf("%02d", lead))
    }
    if (convert_yy) {
        out <- paste0(out, sprintf("%02d", if (trail < 0) -trail else trail))
    }
    out
}

# The single-pass scanner exactly as tzcode's _fmt arranges. tm carries the
# validated component lattice (sec, min, hour, mday, mon, year, wday, yday,
# isdst, zone, gmtoff) and epoch the element's mktime instant for %s.
.rportStrftimeScan <- function(fmt, tm) {
    chars <- strsplit(fmt, "", fixed = TRUE)[[1L]]
    n <- length(chars)
    if (n == 0L) return("")
    digits10 <- c("0", "1", "2", "3", "4", "5", "6", "7", "8", "9")
    out <- ""
    i <- 1L
    while (i <= n) {
        ch <- chars[i]
        if (ch != "%") {
            out <- paste0(out, ch)
            i <- i + 1L
            next
        }
        ## tzcode's pad/width scan-ahead exactly — modifiers consumed only
        ## when the directive lattice ends in Y, the scan otherwise leaving
        ## the digits to fall through as unrecognised directive characters.
        pad <- ""
        width <- -1
        j <- i + 1L
        while (j <= n && chars[j] %in% c(digits10, "_", "+")) j <- j + 1L
        if (j <= n && chars[j] == "Y") {
            p <- i
            repeat {
                p <- p + 1L
                c2 <- if (p <= n) chars[p] else ""
                if (c2 %in% c("0", "+", "_")) {
                    pad <- c2
                } else break
            }
            if (p <= n && chars[p] %in% digits10) {
                width <- 0
                repeat {
                    width <- width * 10 + as.integer(chars[p])
                    if (width > .Machine$integer.max) width <- .Machine$integer.max
                    p <- p + 1L
                    if (!(p <= n && chars[p] %in% digits10)) break
                }
            }
            p <- p - 1L
            i <- p
        }
        i <- i + 1L
        if (i > n) {
            ## A percent closing the format prints itself exactly as the
            ## NUL case of the switch arranges.
            out <- paste0(out, "%")
            break
        }
        d <- chars[i]
        if (d == "E" || d == "O") {
            ## The locale modifiers re-read the next character as the
            ## directive exactly as the goto label arranges.
            i <- i + 1L
            if (i > n) {
                out <- paste0(out, d)
                break
            }
            d <- chars[i]
        }
        recognized <- TRUE
        expansion <- ""
        if (d == "A") {
            expansion <- if (is.na(tm$wday) || tm$wday < 0 || tm$wday >= 7) "?" else .rportStrftimeDayNames[tm$wday + 1]
        } else if (d == "a") {
            expansion <- if (is.na(tm$wday) || tm$wday < 0 || tm$wday >= 7) "?" else .rportStrftimeAbdayNames[tm$wday + 1]
        } else if (d == "B") {
            expansion <- if (is.na(tm$mon) || tm$mon < 0 || tm$mon >= 12) "?" else .rportStrftimeMonNames[tm$mon + 1]
        } else if (d == "b" || d == "h") {
            expansion <- if (is.na(tm$mon) || tm$mon < 0 || tm$mon >= 12) "?" else .rportStrftimeAbmonNames[tm$mon + 1]
        } else if (d == "c") {
            expansion <- .rportStrftimeScan("%a %b %e %H:%M:%S %Y", tm)
        } else if (d == "p") {
            expansion <- if (!is.na(tm$hour) && tm$hour < 12) "AM" else "PM"
        } else if (d == "P") {
            expansion <- if (!is.na(tm$hour) && tm$hour < 12) "am" else "pm"
        } else if (d == "X") {
            expansion <- .rportStrftimeScan("%H:%M:%S", tm)
        } else if (d == "x") {
            expansion <- .rportStrftimeScan("%m/%d/%y", tm)
        } else if (d == "C") {
            expansion <- .rportYconv(tm$year, 1900, TRUE, FALSE)
        } else if (d == "D") {
            expansion <- .rportStrftimeScan("%m/%d/%y", tm)
        } else if (d == "d") {
            expansion <- sprintf("%02d", tm$mday)
        } else if (d == "e") {
            expansion <- sprintf("%2d", tm$mday)
        } else if (d == "F") {
            expansion <- .rportStrftimeScan("%Y-%m-%d", tm)
        } else if (d == "H") {
            expansion <- sprintf("%02d", tm$hour)
        } else if (d == "I") {
            h12 <- tm$hour %% 12
            expansion <- sprintf("%02d", if (h12 == 0) 12 else h12)
        } else if (d == "j") {
            expansion <- sprintf("%03d", tm$yday + 1)
        } else if (d == "k") {
            expansion <- sprintf("%2d", tm$hour)
        } else if (d == "l") {
            h12 <- tm$hour %% 12
            expansion <- sprintf("%2d", if (h12 == 0) 12 else h12)
        } else if (d == "M") {
            expansion <- sprintf("%02d", tm$min)
        } else if (d == "m") {
            expansion <- sprintf("%02d", tm$mon + 1)
        } else if (d == "n") {
            expansion <- "\n"
        } else if (d == "R") {
            expansion <- .rportStrftimeScan("%H:%M", tm)
        } else if (d == "r") {
            expansion <- .rportStrftimeScan("%I:%M:%S %p", tm)
        } else if (d == "S") {
            expansion <- sprintf("%02d", tm$sec)
        } else if (d == "s") {
            expansion <- if (is.na(tm$epoch)) "NA" else sprintf("%.0f", tm$epoch)
        } else if (d == "T") {
            expansion <- .rportStrftimeScan("%H:%M:%S", tm)
        } else if (d == "t") {
            expansion <- "\t"
        } else if (d == "U") {
            expansion <- sprintf("%02d", .rportCdiv(tm$yday + 7 - tm$wday, 7))
        } else if (d == "u") {
            expansion <- sprintf("%d", if (!is.na(tm$wday) && tm$wday == 0) 7 else tm$wday)
        } else if (d == "V" || d == "G" || d == "g") {
            iso <- .rportIsoWeek(tm$year, tm$yday, tm$wday)
            if (d == "V") expansion <- sprintf("%02d", iso$w)
            else if (d == "g") expansion <- .rportYconv(iso$year, iso$base, FALSE, TRUE)
            else expansion <- .rportYconv(iso$year, iso$base, TRUE, TRUE)
        } else if (d == "v") {
            expansion <- .rportStrftimeScan("%e-%b-%Y", tm)
        } else if (d == "W") {
            expansion <- sprintf("%02d", .rportCdiv(tm$yday + 7 - if (!is.na(tm$wday) && tm$wday != 0) tm$wday - 1 else 6, 7))
        } else if (d == "w") {
            expansion <- sprintf("%d", tm$wday)
        } else if (d == "y") {
            expansion <- .rportYconv(tm$year, 1900, FALSE, TRUE)
        } else if (d == "Y") {
            year <- 1900 + tm$year
            ## glibc leaves a bare %Y unpadded. GNU's internal tzcode
            ## pads to four places on the portable and macOS targets.
            if (!nzchar(pad) && (width >= 0 || !.Internal(rportGlibcTime()))) {
                pad <- "0"
                if (width < 0) width <- 4
            }
            numfmt <- "%"
            if (pad == "0" || pad == "+") numfmt <- paste0(numfmt, "0")
            if (width > 0) numfmt <- paste0(numfmt, width)
            numfmt <- paste0(numfmt, "d")
            expansion <- sprintf(numfmt, year)
        } else if (d == "Z") {
            expansion <- if (!is.na(tm$zone)) tm$zone else ""
        } else if (d == "z") {
            if (is.na(tm$isdst) || tm$isdst < 0) {
                expansion <- ""
            } else {
                off <- tm$gmtoff
                if (is.na(off)) off <- 0
                sign <- if (off < 0) "-" else "+"
                adiff <- abs(off)
                mins <- .rportCdiv(adiff, 60)
                hmm <- .rportCdiv(mins, 60) * 100 + .rportCrem(mins, 60)
                expansion <- paste0(sign, sprintf("%04d", hmm))
            }
        } else if (d == "+") {
            expansion <- .rportStrftimeScan("%a %b %e %H:%M:%S %Z %Y", tm)
        } else {
            recognized <- FALSE
        }
        if (recognized) {
            out <- paste0(out, expansion)
        } else {
            ## Unknown directives drop the percent exactly as the switch
            ## fall-through arranges, %% reading as a literal percent.
            out <- paste0(out, d)
        }
        i <- i + 1L
    }
    out
}

# GNU's .Internal(format.POSIXlt(x, format, usetz, digits)) exactly — the
# abstract time lattice recycling components and formats modulo their
# lengths exactly as the C loop arranges, non-finite seconds rendering
# their literal lattice, integer civil fields normalizing through
# validate_tm, and the first %OS of each format truncating fractional
# seconds exactly as the preprocessing arranges.
.rportFormatPOSIXltInternal <- function(x, format, usetz, digits) {
    xc <- unclass(x)
    nn <- min(length(xc), 11L)
    nlen <- integer(11L)
    n <- 0L
    for (k in seq_len(nn)) {
        nlen[k] <- length(xc[[k]])
        if (nlen[k] > n) n <- nlen[k]
    }
    if (n > 0L) {
        for (k in seq_len(nn)) {
            if (nlen[k] == 0L) {
                stop(sprintf("zero-length component [[%d]] in non-empty \"POSIXlt\" structure", k))
            }
        }
    }
    m <- length(format)
    N <- if (n > 0L) max(n, m) else 0L
    ## The instant conversion participates only when some format reads it:
    ## %s prints mktime directly and an absent gmtoff corrects through the
    ## same lattice when %z is present, exactly as the C fixup arranges.
    need_epoch <- any(grepl("%s", format, fixed = TRUE)) || any(grepl("%z", format, fixed = TRUE))
    epochs <- NULL
    if (need_epoch && n > 0L) {
        epochs <- tryCatch(as.numeric(as.POSIXct(x)), error = function(e) NULL)
    }
    ans <- character(N)
    if (N == 0L) return(ans)
    digits10 <- c("0", "1", "2", "3", "4", "5", "6", "7", "8", "9")
    ns0 <- -1
    comp <- function(k, i) {
        vals <- xc[[k]]
        vals[(i - 1) %% length(vals) + 1]
    }
    for (i in seq_len(N)) {
        secs <- as.numeric(comp(1L, i))
        if (!is.finite(secs)) {
            ans[i] <- if (is.na(secs) && !is.nan(secs)) NA_character_
                      else if (is.nan(secs)) "NaN"
                      else if (secs > 0) "Inf" else "-Inf"
            next
        }
        fsecs <- floor(secs)
        tm_sec <- if (fsecs >= -2147483648 && fsecs <= 2147483647) fsecs else NA
        vals <- list(
            sec = tm_sec,
            min = as.numeric(comp(2L, i)),
            hour = as.numeric(comp(3L, i)),
            mday = as.numeric(comp(4L, i)),
            mon = as.numeric(comp(5L, i)),
            year = as.numeric(comp(6L, i)),
            wday = as.numeric(comp(7L, i)),
            yday = as.numeric(comp(8L, i)),
            isdst = as.numeric(comp(9L, i))
        )
        zone <- if (length(xc) >= 10L) as.character(comp(10L, i)) else ""
        gmtoff <- if (length(xc) >= 11L) as.numeric(comp(11L, i)) else NA_real_
        if (is.na(vals$min) || is.na(vals$hour) || is.na(vals$mday) ||
            is.na(vals$mon) || is.na(vals$year)) {
            ans[i] <- NA_character_
            next
        }
        fixed <- .rportValidateTm(vals$sec, vals$min, vals$hour, vals$mday, vals$mon, vals$year)
        civil_year <- 1900 + if (isTRUE(fixed$fatal)) vals$year else fixed$year
        if (isTRUE(fixed$fatal) || !(civil_year < 2147483647 && civil_year > -2147483648)) {
            ans[i] <- NA_character_
            next
        }
        tm <- list(
            sec = fixed$sec, min = fixed$min, hour = fixed$hour,
            mday = fixed$mday, mon = fixed$mon, year = fixed$year,
            wday = vals$wday, yday = vals$yday, isdst = vals$isdst,
            zone = zone, gmtoff = gmtoff,
            epoch = NA_real_
        )
        fmt <- format[(i - 1) %% m + 1]
        ## GNU's %OS preprocessing exactly — the first occurrence reading
        ## a single digit or falling back to digits, truncating rather than
        ## rounding, later occurrences passing through to the scanner.
        os_at <- regexpr("%OS", fmt, fixed = TRUE)[1L]
        if (os_at > 0L) {
            after <- substr(fmt, os_at + 3L, os_at + 3L)
            nused <- 4L
            if (after %in% digits10) {
                ns <- as.integer(after)
            } else {
                if (ns0 == -1) {
                    ns0 <- if (is.null(digits) || is.na(digits)) 0 else digits
                }
                ns <- ns0
                nused <- 3L
            }
            if (ns > 6) ns <- 6
            prefix <- substr(fmt, 1L, os_at - 1L)
            suffix <- substring(fmt, os_at + nused)
            if (ns > 0) {
                s <- fixed$sec + (secs - fsecs)
                t <- 10^ns
                s <- trunc(s * t) / t
                subst <- sprintf(paste0("%0", ns + 3L, ".", ns, "f"), s)
                fmt <- paste0(prefix, subst, suffix)
            } else {
                fmt <- paste0(prefix, "%S", suffix)
            }
        }
        ## The gmtoff fixup exactly — a missing numeric offset correcting
        ## through mktime when the rendering reads %z, the correction also
        ## settling the element isdst exactly as the side effect arranges.
        if (is.na(tm$gmtoff) && grepl("%z", fmt, fixed = TRUE)) {
            naive <- .rportNaiveCivil(fsecs, vals$min, vals$hour, vals$mday, vals$mon, vals$year)
            if (!is.null(epochs)) {
                ep <- epochs[(i - 1) %% length(epochs) + 1]
                if (!is.na(ep)) {
                    tm$gmtoff <- naive - ep
                    if (is.na(tm$isdst) || tm$isdst < 0) tm$isdst <- 0
                }
            }
            if (is.na(tm$gmtoff)) {
                tm$gmtoff <- .rportZoneOffset(zone)
            }
        }
        if (!is.null(epochs)) {
            ep <- epochs[(i - 1) %% length(epochs) + 1]
            if (!is.na(ep)) {
                tm$epoch <- ep - (secs - fsecs)
            }
        }
        out <- .rportStrftimeScan(fmt, tm)
        if (usetz && !is.na(zone) && nzchar(zone)) {
            out <- paste0(out, " ", zone)
        }
        ans[i] <- out
    }
    nm <- names(xc[[6L]])
    if (!is.null(nm)) {
        length(nm) <- n
        names(ans) <- nm[(seq_len(N) - 1L) %% n + 1L]
    }
    ans
}

# GNU's format.POSIXlt exactly — empty formats filling from the midnight
# and fractional lattice exactly as the wrapper arranges, an explicit
# digits re-deriving the %OS precision the seconds actually need, then the
# internal formatter recycling x and format modulo their lengths.
format.POSIXlt <- function(x, format = "", usetz = FALSE,
                           digits = getOption("digits.secs"), ...)
{
    if(!inherits(x, "POSIXlt")) stop("wrong class")
    nf <- length(format)
    useDig <- function(secs, digits) {
        secs <- secs[is.finite(secs)]
        np <- min(6L, as.integer(digits))
        if(np >= 1L) # no unnecessary trailing '0'; use trunc() as .Internal() code:
            for (i in seq_len(np)- 1L)
                if(all( abs(secs - trunc(secs*(ti <- 10^i))/ti) < 1e-6 )) {
                    np <- i
                    break
                }
        np
    }
    if(any(f0 <- format == "")) {
        x_ <- if(nf == 1L) x else x[f0]  # any(f0) & nf = 1  ==>  x[f0] = x
        np <- if(!is.null(digits)) useDig(x_$sec, digits) else 0L
        ## need list `[` method here to get 1:3 ~ {sec, min, hour} :
        times <- unlist(unclass(x_)[1L:3L], use.names = FALSE)
        format[f0] <-
            if(all(times[is.finite(times)] == 0)) "%Y-%m-%d"
            else if(np == 0L) "%Y-%m-%d %H:%M:%S"
            else paste0("%Y-%m-%d %H:%M:%OS", np)
    }
    if(!missing(digits) && !is.null(digits) && digits != getOption("digits.secs", 0L) &&
       any(OS. <- grepl("%OS($|[^0-9])", format))) {
        x_ <- if(nf == 1L) x else x[OS.]
        digits <- useDig(x_$sec, digits)
    }
    ## C code in do_formatPOSIXlt()  *does*  recycle  {x, format}  as needed:
    .rportFormatPOSIXltInternal(x, format, usetz, digits)
}

## keep in sync with print.Date() in dates.R, exactly as GNU arranges.
## rport measures a POSIXlt by its time lattice here because the primitive
## length surface still reports the underlying eleven-component list.
print.POSIXct <-
print.POSIXlt <- function(x, tz = "", usetz = TRUE, max = NULL,
                          digits = getOption("digits.secs"), ...)
{
    if(is.null(max)) max <- getOption("max.print", 9999L)
    FORM <- if(missing(tz))
             function(z) format(z,        usetz=usetz, digits=digits)
        else function(z) format(z, tz=tz, usetz=usetz, digits=digits)
    n <- if(inherits(x, "POSIXlt")) max(lengths(unclass(x))) else length(x)
    if(max < n) {
        print(FORM(x[seq_len(max)]), max=max+1, ...)
        cat(" [ reached 'max' / getOption(\"max.print\") -- omitted",
            n - max, 'entries ]\n')
    } else if(n)
        print(FORM(x), max = max, ...)
    else
        cat(class(x)[1L], "of length 0\n")
    invisible(x)
}


# GNU's is.na / is.nan / is.finite / is.infinite / anyNA for POSIXlt.
is.na.POSIXlt <- function(x) is.na(as.POSIXct(x))
is.nan.POSIXlt <- function(x) is.nan(as.POSIXct(x))
is.finite.POSIXlt <- function(x) is.finite(as.POSIXct(x))
is.infinite.POSIXlt <- function(x) is.infinite(as.POSIXct(x))
anyNA.POSIXlt <- function(x, recursive = FALSE) anyNA(as.POSIXct(x))


Sys.timezone <- function(location = TRUE) {
    if (!location)
        .Deprecated(msg = "Sys.timezone(location = FALSE) is defunct and ignored")
    tz <- Sys.getenv("TZ")
    if (nzchar(tz)) tz else .Internal(rportTimezoneName())
}

sort.POSIXlt <- function(x, decreasing = FALSE, na.last = NA, ...)
    x[order(as.POSIXct(x), na.last = na.last, decreasing = decreasing)]

as.matrix.POSIXlt <- function(x, ...) {
    x$zone <- NULL
    as.matrix(as.data.frame(unclass(x)), ...)
}

c.difftime <- function(..., recursive = FALSE) {
    coerceTimeUnit <- function(x) switch(attr(x, "units"),
        secs = x, mins = 60 * x, hours = 60 * 60 * x,
        days = 60 * 60 * 24 * x, weeks = 60 * 60 * 24 * 7 * x)
    args <- list(...)
    if (!length(args))
        return(.difftime(double(), "secs"))
    ind <- vapply(args, inherits, NA, "difftime")
    pos <- which(!ind)
    units <- sapply(args[ind], attr, "units")
    if (all(units == (un1 <- units[[1L]]))) {
        if (length(pos))
            args[pos] <- lapply(args[pos], as.difftime, units = un1)
        .difftime(unlist(args), un1)
    } else {
        if (length(pos))
            args[pos] <- lapply(args[pos], as.difftime, units = "secs")
        args[ind] <- lapply(args[ind], coerceTimeUnit)
        .difftime(unlist(args), "secs")
    }
}

Summary.difftime <- function(..., na.rm = FALSE, finite = FALSE) {
    coerceTimeUnit <- function(x) as.vector(switch(attr(x, "units"),
        secs = x, mins = 60 * x, hours = 60 * 60 * x,
        days = 60 * 60 * 24 * x, weeks = 60 * 60 * 24 * 7 * x))
    ok <- switch(.Generic, max = , min = , sum = , range = TRUE, FALSE)
    if (!ok)
        stop(gettextf("'%s' not defined for \"difftime\" objects", .Generic), domain = NA)
    if (!...length()) {
        .difftime(do.call(.Generic), "secs")
    } else {
        x <- list(...)
        units <- sapply(x, attr, "units")
        if (all(units == (un1 <- units[[1L]]))) {
            uargs <- lapply(x, as.vector)
        } else {
            uargs <- lapply(x, coerceTimeUnit)
            un1 <- "secs"
        }
        if (.Generic == "range" && isTRUE(finite)) {
            uargs <- lapply(uargs, function(z) z[is.finite(z)])
            na.rm <- TRUE
        }
        .difftime(do.call(.Generic, c(uargs, list(na.rm = na.rm))), un1)
    }
}

`length<-.POSIXct` <- function(x, value) {
    cl <- oldClass(x)
    tz <- attr(x, "tzone")
    y <- unclass(x)
    length(y) <- value
    .POSIXct(y, tz, cl)
}

`length<-.difftime` <- function(x, value) {
    cl <- oldClass(x)
    un <- attr(x, "units")
    y <- unclass(x)
    length(y) <- value
    .difftime(y, un, cl)
}

range.POSIXct <- function(..., na.rm = FALSE, finite = FALSE)
    .rangeNum(..., na.rm = na.rm, finite = finite, isNumeric = function(.) TRUE)

as.POSIXct.Date <- function(x, tz = "UTC", ...)
    .POSIXct(unclass(x) * 86400, tz = tz)

as.POSIXct.POSIXlt <- function(x, tz = "", ...) {
    tzone <- attr(x, "tzone")
    if (missing(tz) && !is.null(tzone))
        tz <- tzone[1L]
    y <- .Internal(as.POSIXct(x, tz))
    .POSIXct(y, tz)
}

as.POSIXct.default <- function(x, tz = "", ...) {
    if (inherits(x, "POSIXct"))
        return(if (missing(tz)) x else .POSIXct(x, tz))
    if (is.null(x))
        return(.POSIXct(integer(), tz))
    if (is.character(x) || is.factor(x))
        return(as.POSIXct(as.POSIXlt(x, tz, ...), tz, ...))
    if (is.logical(x) && all(is.na(x)))
        return(.POSIXct(as.numeric(x), tz))
    stop(gettextf("do not know how to convert '%s' to class %s",
        deparse1(substitute(x)), dQuote("POSIXct")), domain = NA)
}

as.POSIXct.numeric <- function(x, tz = "", origin, ...)
    .POSIXct(if (missing(origin)) x else as.POSIXct(origin, tz = "GMT", ...) + x, tz)

as.POSIXlt.Date <- function(x, tz = "UTC", ...)
    as.POSIXlt(.Internal(Date2POSIXlt(x, tz)), tz = tz)

as.POSIXlt.character <- function(x, tz = "", format,
    tryFormats = c("%Y-%m-%d %H:%M:%OS", "%Y/%m/%d %H:%M:%OS",
                   "%Y-%m-%d %H:%M", "%Y/%m/%d %H:%M",
                   "%Y-%m-%d", "%Y/%m/%d"),
    optional = FALSE, ...) {
    x <- unclass(x)
    if (!missing(format)) {
        res <- strptime(x, format, tz = tz)
        if (nzchar(tz)) attr(res, "tzone") <- tz
        return(res)
    }
    xx <- x[!is.na(x)]
    if (!length(xx)) {
        res <- strptime(x, "%Y/%m/%d")
        if (nzchar(tz)) attr(res, "tzone") <- tz
        return(res)
    } else for (f in tryFormats) if (all(!is.na(strptime(xx, f, tz = tz)))) {
        res <- strptime(x, f, tz = tz)
        if (nzchar(tz)) attr(res, "tzone") <- tz
        return(res)
    }
    if (optional)
        as.POSIXlt.character(rep.int(NA_character_, length(x)), tz = tz)
    else stop("character string is not in a standard unambiguous format")
}

as.POSIXlt.default <- function(x, tz = "", optional = FALSE, ...) {
    if (inherits(x, "POSIXlt"))
        return(if (missing(tz)) x else .POSIXlt(x, tz))
    if (is.null(x))
        return(as.POSIXlt.character(character(), tz))
    if (is.logical(x) && all(is.na(x)))
        return(as.POSIXlt(as.POSIXct.default(x), tz = tz))
    if (optional)
        as.POSIXlt.character(rep.int(NA_character_, length(x)), tz = tz)
    else stop(gettextf("do not know how to convert '%s' to class %s",
        deparse1(substitute(x)), dQuote("POSIXlt")), domain = NA)
}

as.POSIXlt.factor <- function(x, ...) {
    y <- as.POSIXlt(as.character(x), ...)
    names(y$year) <- names(x)
    y
}

as.POSIXlt.numeric <- function(x, tz = "", origin, ...)
    as.POSIXlt(if (missing(origin)) .POSIXct(x, tz) else as.POSIXct(origin, tz = "UTC", ...) + x, tz)

Ops.difftime <- function(e1, e2) {
    coerceTimeUnit <- function(x) {
        u <- attr(x, "units")
        x <- unclass(x)
        attr(x, "units") <- NULL
        switch(u, secs = x, mins = 60 * x, hours = 60 * 60 * x,
            days = 60 * 60 * 24 * x, weeks = 60 * 60 * 24 * 7 * x)
    }
    if (nargs() == 1L) {
        switch(.Generic, `+` = {
        }, `-` = {
            e1[] <- -unclass(e1)
        }, stop(gettextf("unary '%s' not defined for \"difftime\" objects",
            .Generic), domain = NA, call. = FALSE))
        return(e1)
    }
    boolean <- switch(.Generic, `<` = , `>` = , `==` = , `!=` = ,
        `<=` = , `>=` = TRUE, FALSE)
    if (boolean) {
        if (inherits(e1, "difftime") && inherits(e2, "difftime")) {
            e1 <- coerceTimeUnit(e1)
            e2 <- coerceTimeUnit(e2)
        }
        NextMethod(.Generic)
    } else if (.Generic == "+" || .Generic == "-") {
        if (inherits(e1, "difftime") && !inherits(e2, "difftime"))
            return(.difftime(NextMethod(.Generic), units = attr(e1, "units")))
        if (!inherits(e1, "difftime") && inherits(e2, "difftime"))
            return(.difftime(NextMethod(.Generic), units = attr(e2, "units")))
        u1 <- attr(e1, "units")
        if (attr(e2, "units") == u1) {
            .difftime(NextMethod(.Generic), units = u1)
        } else {
            e1 <- coerceTimeUnit(e1)
            e2 <- coerceTimeUnit(e2)
            .difftime(NextMethod(.Generic), units = "secs")
        }
    } else {
        stop(gettextf("'%s' not defined for \"difftime\" objects",
            .Generic), domain = NA)
    }
}

`*.difftime` <- function(e1, e2) {
    if (inherits(e1, "difftime") && inherits(e2, "difftime"))
        stop("both arguments of * cannot be \"difftime\" objects")
    if (inherits(e2, "difftime")) {
        tmp <- e1
        e1 <- e2
        e2 <- tmp
    }
    .difftime(e2 * unclass(e1), attr(e1, "units"))
}

`/.difftime` <- function(e1, e2) {
    if (inherits(e2, "difftime"))
        stop("second argument of / cannot be a \"difftime\" object")
    .difftime(unclass(e1) / e2, attr(e1, "units"))
}
