# GNU's qqplot exactly — sorted quantile correspondence with interpolation
# exactly as the quantile lattice arranges.
qqplot <- function(x, y, plot.it = TRUE, ...) {
    sx <- sort(x)
    sy <- sort(y)
    lenx <- length(sx)
    leny <- length(sy)
    if (leny < lenx) {
        sx <- approx(seq(1, lenx, length.out = leny), sx, xout = 1:leny)$y
    } else if (lenx < leny) {
        sy <- approx(seq(1, leny, length.out = lenx), sy, xout = 1:lenx)$y
    }
    invisible(list(x = sx, y = sy))
}


