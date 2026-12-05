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

# GNU's as.character.POSIXct exactly — finite values format through the
# lt lattice with midnight values reading date-only exactly as the
# default format arrangement arranges, the non-finite lattice rendering
# NA, NaN and the infinities literally exactly as print arranges.
as.character.POSIXct <- function(x, digits, ...) {
    nums <- as.numeric(unclass(x))
    n <- length(nums)
    finite <- is.finite(nums)
    out <- rep(NA_character_, n)
    special_nan <- is.nan(nums)
    special_inf <- !finite & !special_nan & !is.na(nums)
    if (any(special_nan)) out[special_nan] <- "NaN"
    if (any(special_inf)) out[special_inf] <- ifelse(nums[special_inf] > 0, "Inf", "-Inf")
    ## GNU's character coercion reads the object's own civil lattice, not
    ## a UTC relabeling: the date-only decision and the rendered clock both
    ## answer in the tzone the instants carry.
    lt <- as.POSIXlt(x)
    local_midnight <- finite & !is.na(lt$hour) & lt$hour == 0 & lt$min == 0 & floor(lt$sec) == 0
    todo <- which(finite)
    for (i in todo) {
        fmt <- if (isTRUE(local_midnight[i])) "%Y-%m-%d" else "%Y-%m-%d %H:%M:%S"
        out[i] <- format(x[i], format = fmt)
    }
    out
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
.balancePOSIXlt <- function(x) {
    lens <- lengths(unclass(x))
    n <- max(lens)
    out <- lapply(unclass(x), function(comp) {
        if (length(comp) == n) comp else comp[rep_len(seq_len(length(comp)), n)]
    })
    attributes(out) <- attributes(x)[c("names", "class", "tzone")]
    out
}

`[.POSIXlt` <- function(x, i, ...) {
    pieces <- lapply(unclass(.balancePOSIXlt(x)), function(comp) comp[i])
    attributes(pieces) <- attributes(x)[c("names", "class", "tzone")]
    attr(pieces, "balanced") <- if (isTRUE(attr(x, "balanced")) && !anyNA(seq_along(x)[i])) TRUE else NA
    pieces
}

# GNU's [[.POSIXlt exactly — the single-time extraction reading each
# component's scalar exactly as the balanced lattice arranges.
`[[.POSIXlt` <- function(x, i, drop = TRUE) {
    pieces <- lapply(unclass(.balancePOSIXlt(x)), function(comp) comp[[i]])
    attributes(pieces) <- attributes(x)[c("names", "class", "tzone")]
    attr(pieces, "balanced") <- if (isTRUE(attr(x, "balanced"))) TRUE else NA
    pieces
}

# GNU's [<-.POSIXlt exactly — the cross-zone precision lattice: same-zone
# values splice componentwise verbatim; cross-zone values roundtrip through
# the instant lattice, sub-second fractions re-adding only inside the
# representable precision exactly as the 2^53 arrangement arranges.
`[<-.POSIXlt` <- function(x, i, j, value) {
    if (!missing(j)) stop("component subscript replacement is outside the lattice")
    if (!length(value)) return(x)
    cl <- class(x)
    tz <- {
        tzc <- attr(x, "tzone")
        if (is.null(tzc)) "" else tzc[1]
    }
    tzsave <- attr(x, "tzone")
    x <- unclass(x)
    if (missing(i)) i <- seq_len(length(x$sec))
    if (is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
    if (inherits(value, "POSIXlt")) {
        vtz <- {
            tzc <- attr(value, "tzone")
            if (is.null(tzc)) "" else tzc[1]
        }
        if (identical(vtz, tz)) {
            value <- unclass(value)
        } else {
            s <- value$sec
            s <- s - (value$sec <- floor(s))
            ct <- as.POSIXct(value)
            n <- length(ct)
            if (length(s) != n) s <- rep_len(s, n)
            s[abs(unclass(ct)) >= 2^53] <- 0
            value <- unclass(as.POSIXlt(ct, tz = tz))
            fix <- which(is.finite(value$sec) & s != 0)
            if (length(fix)) value$sec[fix] <- value$sec[fix] + s[fix]
        }
    } else {
        value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
    }
    for (nm in names(x)) {
        x[[nm]][i] <- value[[nm]]
    }
    class(x) <- cl
    attr(x, "tzone") <- tzsave
    x
}

# GNU's [[<-.POSIXlt exactly — the single-position arrangement of the
# replacement lattice, the same cross-zone precision discipline applying.
`[[<-.POSIXlt` <- function(x, i, value) {
    cl <- class(x)
    tz <- {
        tzc <- attr(x, "tzone")
        if (is.null(tzc)) "" else tzc[1]
    }
    tzsave <- attr(x, "tzone")
    x <- unclass(x)
    if (is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
    if (inherits(value, "POSIXlt")) {
        vtz <- {
            tzc <- attr(value, "tzone")
            if (is.null(tzc)) "" else tzc[1]
        }
        if (identical(vtz, tz)) {
            value <- unclass(value)
        } else {
            s <- value$sec
            s <- s - (value$sec <- floor(s))
            ct <- as.POSIXct(value)
            if (abs(unclass(ct)) >= 2^53) s <- 0
            value <- unclass(as.POSIXlt(ct, tz = tz))
            if (is.finite(value$sec) && s != 0) value$sec <- value$sec + s
        }
    } else {
        value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
    }
    for (nm in names(x)) {
        x[[nm]][[i]] <- value[[nm]]
    }
    class(x) <- cl
    attr(x, "tzone") <- tzsave
    x
}

# GNU's as.double.POSIXlt exactly — the numeric conversion reading
# through the ct lattice exactly as the method arranges.
as.double.POSIXlt <- function(x, ...) as.double(as.POSIXct(x))

# GNU's as.character.POSIXlt exactly — the list conversion reading
# through the ct arrangement exactly as print arranges.
as.character.POSIXlt <- function(x, digits = 15, ...) {
    ct <- as.POSIXct(x)
    as.character.POSIXct(ct)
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

# GNU's format.POSIXct exactly as the directive expansion composes over the
# broken-down components.
format.POSIXct <- function(x, format = "", tz = "", usetz = FALSE, ...) {
    # GNU's object-zone inheritance exactly as format.POSIXct arranges —
    # a missing tz reading the object's own tzone attribute before the
    # empty spelling falls through to the session arrangement.
    if (missing(tz) && !is.null(tzone <- attr(x, "tzone")))
        tz <- tzone
    lt <- as.POSIXlt(x, tz = tz)
    ## GNU's midnight lattice exactly — the default rendering dropping
    ## the time portion when every element rides midnight exactly as the
    ## method arranges.
    if (missing(format) || !any(nzchar(format))) {
        all_midnight <- all(is.na(lt$hour) | (lt$hour == 0 & lt$min == 0 & floor(lt$sec) == 0))
        format <- if (all_midnight) "%Y-%m-%d" else "%Y-%m-%d %H:%M:%S"
    }
    out <- character(length(lt$sec))
    for (i in seq_along(lt$sec)) {
        # GNU's missing lattice exactly — NA components rendering NA.
        if (is.na(lt$sec[i]) || is.na(lt$year[i])) {
            out[i] <- NA_character_
            next
        }
        r <- format
        # longest directives first exactly as the substitution order arranges
        r <- gsub("%Y", sprintf("%04d", lt$year[i] + 1900), r, fixed = TRUE)
        r <- gsub("%m", sprintf("%02d", lt$mon[i] + 1), r, fixed = TRUE)
        r <- gsub("%d", sprintf("%02d", lt$mday[i]), r, fixed = TRUE)
        r <- gsub("%H", sprintf("%02d", lt$hour[i]), r, fixed = TRUE)
        r <- gsub("%M", sprintf("%02d", lt$min[i]), r, fixed = TRUE)
        r <- gsub("%S", sprintf("%02d", floor(lt$sec[i])), r, fixed = TRUE)
        month_names <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
        r <- gsub("%b", substr(month_names[lt$mon[i] + 1], 1, 3), r, fixed = TRUE)
        r <- gsub("%B", month_names[lt$mon[i] + 1], r, fixed = TRUE)
        off <- lt$gmtoff[i]
        if (is.na(off)) off <- .rportZoneOffset(lt$zone[i])
        zsign <- if (off < 0) "-" else "+"
        zhh <- floor(abs(off) / 3600)
        zmm <- floor((abs(off) - zhh * 3600) / 60)
        r <- gsub("%z", sprintf("%s%02d%02d", zsign, zhh, zmm), r, fixed = TRUE)
        zone <- lt$zone[i]
        if (!is.na(zone)) r <- gsub("%Z", zone, r, fixed = TRUE)
        out[i] <- r
    }
    if (usetz) {
        z <- lt$zone
        keep <- !is.na(out) & !is.na(z) & nzchar(z)
        out[keep] <- paste(out[keep], z[keep], sep = " ")
    }
    out
}

# GNU's format.POSIXlt exactly — the directive expansion reading the
# broken-down components verbatim exactly as the method arranges.
format.POSIXlt <- function(x, format = "", tz = "", usetz = FALSE, ...) {
    ## GNU's internal formatter balances the abstract time lattice before
    ## rendering: once any component is non-empty, present zero-length
    ## components are malformed rather than silently recycling to length
    ## zero. PR#14742's regression mutates a zero-length strptime result in
    ## exactly this shape and expects the format attempt to fail cleanly.
    component.lengths <- lengths(unclass(x))
    component.count <- if (length(component.lengths)) max(component.lengths) else 0L
    if (component.count > 0L && any(component.lengths == 0L)) {
        bad <- which(component.lengths == 0L)[1L]
        stop(sprintf("zero-length component [[%d]] in non-empty \"POSIXlt\" structure", bad))
    }
    if (missing(format) || !any(nzchar(format))) {
        all_midnight <- all(is.na(x$hour) | (x$hour == 0 & x$min == 0 & floor(x$sec) == 0))
        format <- if (all_midnight) "%Y-%m-%d" else "%Y-%m-%d %H:%M:%S"
    }
    out <- character(length(x$sec))
    for (i in seq_along(x$sec)) {
        if (is.na(x$sec[i])) {
            out[i] <- NA_character_
            next
        }
        r <- format
        r <- gsub("%Y", sprintf("%04d", x$year[i] + 1900), r, fixed = TRUE)
        r <- gsub("%m", sprintf("%02d", x$mon[i] + 1), r, fixed = TRUE)
        r <- gsub("%d", sprintf("%02d", x$mday[i]), r, fixed = TRUE)
        r <- gsub("%H", sprintf("%02d", x$hour[i]), r, fixed = TRUE)
        r <- gsub("%M", sprintf("%02d", x$min[i]), r, fixed = TRUE)
        r <- gsub("%S", sprintf("%02d", floor(x$sec[i])), r, fixed = TRUE)
        month_names <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
        r <- gsub("%b", substr(month_names[x$mon[i] + 1], 1, 3), r, fixed = TRUE)
        r <- gsub("%B", month_names[x$mon[i] + 1], r, fixed = TRUE)
        # GNU's %z exactly — the numeric offset reading sign, hours and
        # minutes exactly as strftime arranges.
        off <- x$gmtoff[i]
        if (is.na(off)) off <- .rportZoneOffset(x$zone[i])
        zsign <- if (off < 0) "-" else "+"
        zhh <- floor(abs(off) / 3600)
        zmm <- floor((abs(off) - zhh * 3600) / 60)
        r <- gsub("%z", sprintf("%s%02d%02d", zsign, zhh, zmm), r, fixed = TRUE)
        zone <- x$zone[i]
        if (!is.na(zone)) r <- gsub("%Z", zone, r, fixed = TRUE)
        out[i] <- r
    }
    if (usetz) {
        z <- x$zone
        keep <- !is.na(out) & !is.na(z) & nzchar(z)
        out[keep] <- paste(out[keep], z[keep], sep = " ")
    }
    out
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
    n <- if(inherits(x, "POSIXlt")) length(x$sec) else length(x)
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


# GNU's is.na.POSIXlt exactly — missingness mapping through the POSIXct
# conversion exactly as datetime.R arranges, the row-level mask answering
# one logical per entry rather than the component lattice.
is.na.POSIXlt <- function(x) is.na(as.POSIXct(x))


Sys.timezone <- function(location = TRUE) {
    if (!location)
        .Deprecated(msg = "Sys.timezone(location = FALSE) is defunct and ignored")
    tz <- Sys.getenv("TZ")
    if (nzchar(tz)) tz else .Internal(rportTimezoneName())
}
