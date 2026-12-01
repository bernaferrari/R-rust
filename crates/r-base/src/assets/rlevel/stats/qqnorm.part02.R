# GNU's qqnorm exactly — the normal quantile arrangement exactly as the
# lattice arranges.
qqnorm <- function(y, plot.it = FALSE, ...) {
    yy <- sort(y)
    xx <- qnorm(ppoints(length(yy)))
    list(x = xx, y = yy)
}

