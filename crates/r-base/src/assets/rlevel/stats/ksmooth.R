# GNU's ksmooth exactly — Nadaraya-Watson convolution with the box and
# normal bandwidth scalings, sorted evaluation points, and the empty-denominator
# NA discipline of BDRksmooth.
ksmooth <- function(x, y, kernel = c("box", "normal"), bandwidth = 0.5,
                    range.x = range(x), n.points = max(100, length(x)), x.points) {
    if (missing(y) || is.null(y))
        stop("numeric y must be supplied.\nFor density estimation use density()")
    kernel <- match.arg(kernel, c("box", "normal"))
    if (missing(x.points)) {
        x.points <- seq(range.x[1], range.x[2], length.out = n.points)
    } else {
        x.points <- sort(x.points[!is.na(x.points)])
        n.points <- length(x.points)
        if (!n.points) return(list(x = numeric(0), y = numeric(0)))
    }
    ord <- order(x)
    xs <- x[ord]
    ys <- y[ord]
    bw <- bandwidth
    cutoff <- 0
    if (kernel == "box") {
        bw <- bw * 0.5
        cutoff <- bw
    } else {
        bw <- bw * 0.3706506
        cutoff <- 4 * bw
    }
    n <- length(xs)
    np <- length(x.points)
    yp <- rep(NA_real_, np)
    imin <- 1
    while (imin <= n && xs[imin] < x.points[1] - cutoff) imin <- imin + 1
    for (j in 1:np) {
        num <- 0
        den <- 0
        x0 <- x.points[j]
        if (imin <= n) {
            for (i in imin:n) {
                if (xs[i] < x0 - cutoff) {
                    imin <- i
                } else {
                    if (xs[i] > x0 + cutoff) break
                    u <- abs(xs[i] - x0) / bw
                    w <- if (kernel == "box") 1 else exp(-0.5 * u * u)
                    num <- num + w * ys[i]
                    den <- den + w
                }
            }
        }
        if (den > 0) yp[j] <- num / den
    }
    list(x = x.points, y = yp)
}


