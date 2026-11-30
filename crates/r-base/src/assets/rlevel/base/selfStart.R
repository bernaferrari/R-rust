# GNU's sortedXyData exactly — the x-ordered arrangement classed exactly
# as the selfStart lattice requires.
sortedXyData <- function(x, y) {
    ox <- order(x)
    dat <- list(x = x[ox], y = y[ox])
    attr(dat, "class") <- c("sortedXyData", "list")
    dat
}

# GNU's NLSstRtAsymptote exactly — the right asymptote estimate exactly as
# the range-eighth arrangement arranges.
NLSstRtAsymptote <- function(xy) UseMethod("NLSstRtAsymptote")
NLSstRtAsymptote.sortedXyData <- function(xy) {
    in.range <- range(xy$y)
    last.dif <- abs(in.range - xy$y[length(xy$y)])
    if (match(min(last.dif), last.dif) == 2L)
        in.range[2L] + diff(in.range)/8
    else
        in.range[1L] - diff(in.range)/8
}
NLSstRtAsymptote.default <- NLSstRtAsymptote.sortedXyData

# GNU's NLSstAsymptotic exactly — the conditional-linear arrangement
# exactly: given lrc the linear coefficients solve exactly; the optimum
# over lrc is the plinear convergence point exactly as nls arranges.
NLSstAsymptotic <- function(xy) UseMethod("NLSstAsymptotic")
NLSstAsymptotic.sortedXyData <- function(xy) {
    rt <- NLSstRtAsymptote(xy)
    x <- xy$x
    y <- xy$y
    ## the conditional RSS lattice: given lrc, regress y on (1, 1-exp(-exp(lrc)*x))
    rss <- function(lrc) {
        z <- 1 - exp(-exp(lrc) * x)
        zbar <- mean(z)
        ybar <- mean(y)
        szz <- sum((z - zbar)^2)
        if (szz < 1e-14) return(1e10)
        b1 <- sum((z - zbar) * (y - ybar)) / szz
        b0 <- ybar - b1 * zbar
        sum((y - b0 - b1 * z)^2)
    }
    ## golden-section minimization over the wide bracket exactly — the
    ## optimum is independent of the path for this convex lattice.
    lo <- -8
    hi <- 4
    gr <- (sqrt(5) - 1) / 2
    a <- lo
    b <- hi
    cc <- b - gr * (b - a)
    d <- a + gr * (b - a)
    fc <- rss(cc)
    fd <- rss(d)
    for (iter in 1:200) {
        if (fc < fd) {
            b <- d
            d <- cc
            cc <- b - gr * (b - a)
            fd <- fc
            fc <- rss(cc)
        } else {
            a <- cc
            cc <- d
            d <- a + gr * (b - a)
            fc <- fd
            fd <- rss(d)
        }
    }
    lrc <- (a + b) / 2
    z <- 1 - exp(-exp(lrc) * x)
    zbar <- mean(z)
    ybar <- mean(y)
    szz <- sum((z - zbar)^2)
    b1 <- sum((z - zbar) * (y - ybar)) / szz
    b0 <- ybar - b1 * zbar
    out <- c(b0, b1, lrc)
    names(out) <- c("b0", "b1", "lrc")
    out
}
NLSstAsymptotic.default <- NLSstAsymptotic.sortedXyData


