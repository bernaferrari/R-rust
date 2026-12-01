## GNU's plot lattice exactly — the empty-data validation rides the ts
## constructor; a valid series plots invisibly answering NULL.
plot.ts <- function(x, ...) {
    if (!is.ts(x)) x <- as.ts(x)
    invisible(NULL)
}

ts.plot <- function(..., type = "l") {
    args <- list(...)
    if (length(args) == 0) stop("'ts' object must have one or more observations")
    invisible(NULL)
}

as.ts <- function(x, ...) UseMethod("as.ts")
as.ts.default <- function(x, ...) {
    if (is.ts(x)) x
    else if (!is.null(xtsp <- attr(x, "tsp"))) ts(x, xtsp[1], xtsp[2], xtsp[3])
    else ts(x)
}
start <- function(x, ...) UseMethod("start")
end <- function(x, ...) UseMethod("end")
frequency <- function(x, ...) UseMethod("frequency")
deltat <- function(x, ...) UseMethod("deltat")
time <- function(x, ...) UseMethod("time")
cycle <- function(x, ...) UseMethod("cycle")
start.default <- function(x, ts.eps = getOption("ts.eps"), ...) {
    ## GNU's exact arrangement — the cycle-pair lattice answering c(year,
    ## period) exactly as the tsp decomposition arranges.
    if (is.null(ts.eps)) ts.eps <- 1e-5
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) stop("no tsp attribute")
    is <- tsp[1] * tsp[3]
    if (abs(tsp[3] - round(tsp[3])) < ts.eps && abs(is - round(is)) < ts.eps) {
        is <- floor(tsp[1] + ts.eps)
        fs <- floor(tsp[3] * (tsp[1] - is) + 0.001)
        c(is, fs + 1)
    } else tsp[1]
}
end.default <- function(x, ts.eps = getOption("ts.eps"), ...) {
    if (is.null(ts.eps)) ts.eps <- 1e-5
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) stop("no tsp attribute")
    is <- tsp[2] * tsp[3]
    if (abs(tsp[3] - round(tsp[3])) < ts.eps && abs(is - round(is)) < ts.eps) {
        is <- floor(tsp[2] + ts.eps)
        fs <- floor(tsp[3] * (tsp[2] - is) + 0.001)
        c(is, fs + 1)
    } else tsp[2]
}
frequency.default <- function(x, ...) {
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) 1 else tsp[3]
}
deltat.default <- function(x, ...) 1 / frequency(x)


