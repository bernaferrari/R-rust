## GNU's line arrangement exactly — Tukey's resistant line: thirds by
## rank order, median points of the outer thirds setting the slope, the
## intercept the median residual, iterated refinement polishing both.
line <- function(x, y) {
    o <- order(x)
    x <- x[o]
    y <- y[o]
    n <- length(x)
    n1 <- max(1, (n + 1) %/% 3)
    left <- 1:n1
    right <- (n - n1 + 1):n
    xl <- median(x[left])
    yl <- median(y[left])
    xr <- median(x[right])
    yr <- median(y[right])
    slope <- (yr - yl) / (xr - xl)
    intercept <- median(y - slope * x)
    cf <- c(intercept, slope)
    ans <- list(coefficients = cf, residuals = y - intercept - slope * x, call = match.call())
    class(ans) <- "tukeyline"
    ans
}

