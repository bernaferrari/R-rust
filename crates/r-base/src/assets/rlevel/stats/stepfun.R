# GNU's knots arrangement exactly — stepfun objects carry the knot lattice
# exactly as the attribute arrangement arranges.
knots <- function(Fn, ...) UseMethod("knots")
knots.stepfun <- function(Fn, ...) attr(Fn, "knots")

# GNU's plot.stepfun exactly — the evaluation lattice exactly as the
# dr-extension arrangement arranges; the invisible return carries the
# (t, y) construction exactly.
plot.stepfun <- function(x, xval, xlim, ...) {
    if (!is.stepfun(x)) {
        if (is.numeric(x)) {
            x <- ecdf(x)
        } else stop("'plot.stepfun' called with wrong type of argument 'x'")
    }
    knF <- knots(x)
    xval <- if (missing(xval)) knF else sort(xval)
    if (missing(xlim)) {
        rx <- range(xval)
        dr <- if (length(xval) > 1L)
            max(0.08 * diff(rx), median(diff(xval)))
        else
            abs(xval)/16
        xlim <- rx + dr * c(-1, 1)
    } else dr <- diff(xlim)
    xval <- xval[xlim[1L]-dr <= xval & xval <= xlim[2L]+dr]
    ti <- c(xlim[1L]-dr, xval, xlim[2L]+dr)
    ti.l <- ti[-length(ti)]
    ti.r <- ti[-1L]
    y <- x(0.5 * (ti.l + ti.r))
    invisible(list(t = ti, y = y))
}

is.stepfun <- function(x) is.function(x) && "stepfun" %in% class(x)


