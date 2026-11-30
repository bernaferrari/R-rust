# GNU's spline exactly — the interpolation evaluated over xout exactly as
# the splinefun arrangement arranges.
spline <- function(x, y = NULL, n = 512, method = "fmm", xmin = min(x), xmax = max(x), xout) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    f <- splinefun(x, y, method = method)
    if (missing(xout)) xout <- seq(xmin, xmax, length.out = n)
    list(x = xout, y = f(xout))
}
