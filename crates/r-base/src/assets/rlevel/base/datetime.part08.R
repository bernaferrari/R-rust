## GNU's as.character.POSIXt exactly as base/R/datetime.R arranges.
as.character.POSIXt <- function(x,
                                digits = if(inherits(x, "POSIXlt")) 14L else 6L,
                                OutDec = ".",
                                ...) {
    if(length(dotn <- ...names()) && "format" %in% dotn)
        warning("as.character(td, ..) no longer obeys a 'format' argument; use format(td, ..) ?")
    if(missing(digits)) force(digits)
    else if(!is.numeric(digits)) stop("'digits' must be numeric, integer valued")
    x <- balancePOSIXlt(as.POSIXlt(x))
    s <- x$sec
    time <- x$hour + x$min + s
    isNA <- is.na(s) & !is.nan(s)
    ok <- is.finite(time)
    r <- character(length(ok))
    if(anyN <- !all(ok)) {
        r[   !ok &  isNA] <- NA
        i <- !ok & !isNA
        r[i] <- as.character(s[i])
    }
    if(any(ok)) {
        if(anyN) { x <- x[ok]; time <- time[ok] }
        r1 <- sprintf("%d-%02d-%02d", 1900 + x$year, x$mon+1L, x$mday)
        if(any(n0 <- time != 0)) {
            s <- round(x$sec[n0], digits)
            if(getOption("OutDec") != OutDec) { op <- options(OutDec = OutDec); on.exit(options(op)) }
            if(getOption("scipen") <= min(digits)) {
                o2 <- options(scipen = max(digits)+1L); on.exit(options(o2), add=TRUE) }
            sch <- as.character(s)
            sci <- grepl("[eE]", sch)
            if (any(sci)) {
                fmt_d <- paste0("%.", max(as.integer(digits), 1L), "f")
                sch[sci] <- sub("\\.?0+$", "", sprintf(fmt_d, s[sci]))
            }
            if (OutDec != ".") sch <- sub(".", OutDec, sch, fixed = TRUE)
            sch <- paste0(c("","0")[(s < 10) + 1L], sch)
            r1[n0] <- paste(r1[n0], sprintf("%02d:%02d:%s", x$hour[n0], x$min[n0], sch))
        }
        r[ok] <- r1
    }
    r
}

## GNU's diff.POSIXt exactly — POSIXlt converting through POSIXct, then
## successive datetime subtraction carrying the Ops.difftime result. The
## NA lattice is the subtraction lattice; unlike a numeric modulo probe it
## never collapses missing differences into a scalar truth test.
diff.POSIXt <- function (x, lag = 1L, differences = 1L, ...)
{
    if (length(lag) != 1L || length(differences) > 1L || lag < 1L || differences < 1L)
        stop("'lag' and 'differences' must be integers >= 1")
    r <- if(inherits(x, "POSIXlt")) as.POSIXct(x) else x
    i1 <- -seq_len(lag)
    if (is.matrix(x))
        for (i in seq_len(differences))
            r <- r[i1, , drop = FALSE] -
                r[seq_len(max(nrow(r) - lag, 0L)), , drop = FALSE]
    else
        for (i in seq_len(differences))
            r <- r[i1] - `length<-`(r, max(length(r) - lag, 0L))
    dots <- list(...)
    if("units" %in% names(dots) && dots$units != "auto")
        units(r) <- match.arg(dots$units, choices = setdiff(eval(formals(difftime)$units), "auto"))
    r
}

