# GNU's shapiro.test exactly — the swilk lattice ported verbatim: the
# coefficient normalization through the c1/c2 polynomials, the range-scaled
# accumulation, and W through the ssassx form exactly as the Fortran arranges.
shapiro.test <- function(x) {
    x <- sort(x[is.finite(x)])
    n <- length(x)
    poly.sw <- function(cc, x) {
        nord <- length(cc)
        ret <- cc[1]
        if (nord > 1) {
            pp <- x * cc[nord]
            for (j in (nord - 1):2) {
                if (j >= 2) pp <- (pp + cc[j]) * x
            }
            ret <- ret + pp
        }
        ret
    }
    nn2 <- n %/% 2
    a <- numeric(nn2 + 1)
    small <- 1e-19
    g <- c(-2.273, 0.459)
    c1 <- c(0, 0.221157, -0.147981, -2.07119, 4.434685, -2.706056)
    c2 <- c(0, 0.042981, -0.293762, -1.752461, 5.682633, -3.582633)
    c3 <- c(0.544, -0.39978, 0.025054, -6.714e-4)
    c4 <- c(1.3822, -0.77857, 0.062767, -0.0020322)
    c5 <- c(-1.5861, -0.31082, -0.083751, 0.0038915)
    c6 <- c(-0.4803, -0.082676, 0.0030302)
    an <- n
    # 1-based indexing exactly as the Fortran: a[1]..a[nn2]
    av <- numeric(nn2)
    if (n == 3) {
        av[1] <- 0.70710678
    } else {
        an25 <- an + 0.25
        summ2 <- 0
        for (i in 1:nn2) {
            av[i] <- qnorm((i - 0.375) / an25)
            summ2 <- summ2 + av[i]^2
        }
        summ2 <- summ2 * 2
        ssumm2 <- sqrt(summ2)
        rsn <- 1 / sqrt(an)
        a1 <- poly.sw(c1, rsn) - av[1] / ssumm2
        if (n > 5) {
            i1 <- 3
            a2 <- -av[2] / ssumm2 + poly.sw(c2, rsn)
            fac <- sqrt((summ2 - 2 * av[1]^2 - 2 * av[2]^2) / (1 - 2 * a1^2 - 2 * a2^2))
            av[2] <- a2
        } else {
            i1 <- 2
            fac <- sqrt((summ2 - 2 * av[1]^2) / (1 - 2 * a1^2))
        }
        av[1] <- a1
        for (i in i1:nn2) {
            if (i <= nn2) av[i] <- av[i] / (-fac)
        }
    }
    range <- x[n] - x[1]
    # the accumulation loops exactly as the C arranges — i and j are
    # 0-based positions with x accessed at i+1 in the 1-based vector
    xx <- x[1] / range
    sx <- xx
    sa <- -av[1]
    i <- 1
    j <- n - 1
    while (i < n) {
        xi <- x[i + 1] / range
        sx <- sx + xi
        i <- i + 1
        if (i != j) sa <- sa + sign(i - j) * av[min(i, j)]
        xx <- xi
        j <- j - 1
    }
    sa <- sa / n
    sx <- sx / n
    ssa <- 0
    ssx <- 0
    sax <- 0
    i <- 0
    j <- n - 1
    while (i < n) {
        if (i != j) {
            asa <- sign(i - j) * av[1 + min(i, j)] - sa
        } else {
            asa <- -sa
        }
        xsx <- x[i + 1] / range - sx
        ssa <- ssa + asa * asa
        ssx <- ssx + xsx * xsx
        sax <- sax + asa * xsx
        i <- i + 1
        j <- j - 1
    }
    ssassx <- sqrt(ssa * ssx)
    w1 <- (ssassx - sax) * (ssassx + sax) / (ssa * ssx)
    W <- 1 - w1
    # the p-value transform exactly as the gamma/m/s lattice arranges
    pw <- 0
    if (n == 3) {
        pw <- 1.90985931710274 * (asin(sqrt(W)) - 1.04719755119660)
        # GNU clamps the tiny negative rounding residue around the exact
        # boundary to zero before returning.
        if (pw < 0) pw <- 0
    } else {
        y <- log(w1)
        xx2 <- log(an)
        if (n <= 11) {
            gamma <- poly.sw(g, an)
            if (y < gamma) {
                y <- -log(gamma - y)
                m <- poly.sw(c3, an)
                sdv <- exp(poly.sw(c4, an))
                pw <- pnorm(y, m, sdv)
            }
        } else {
            m <- poly.sw(c5, xx2)
            sdv <- exp(poly.sw(c6, xx2))
            pw <- pnorm(y, m, sdv)
        }
    }
    structure(list(statistic = structure(W, names = "W"),
                   p.value = pw,
                   method = "Shapiro-Wilk normality test"),
              class = "htest")
}


