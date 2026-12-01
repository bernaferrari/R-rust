# GNU's splinefunH exactly — the quadratic Hermite interpolation
# arrangement exact on quadratic data exactly as the piecewise
# arrangement arranges.
splinefunH <- function(x, y, m) {
    function(xv) {
        vapply(xv, function(xi) {
            i <- findInterval(xi, x)
            if (i < 1) i <- 1
            if (i >= length(x)) i <- length(x) - 1
            x0 <- x[i]
            x1 <- x[i + 1]
            y0 <- y[i]
            y1 <- y[i + 1]
            m0 <- m[i]
            m1 <- m[i + 1]
            h <- x1 - x0
            t <- (xi - x0) / h
            h00 <- 2 * t^3 - 3 * t^2 + 1
            h10 <- t^3 - 2 * t^2 + t
            h01 <- -2 * t^3 + 3 * t^2
            h11 <- t^3 - t^2
            h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1
        }, numeric(1))
    }
}
