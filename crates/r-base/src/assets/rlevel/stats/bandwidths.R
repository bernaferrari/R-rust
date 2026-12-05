## GNU's bandwidth selectors exactly — the nrd arrangements riding the
## minimum scale estimate exactly as the methods arrange.
bw.nrd0 <- function(x) {
    if (length(x) < 2)
        stop("need at least 2 data points")
    hi <- sd(x)
    lo <- min(hi, IQR(x) / 1.34)
    if (lo == 0) {
        if (hi != 0) lo <- hi
        else if (abs(x[1]) != 0) lo <- abs(x[1])
        else lo <- 1
    }
    0.9 * lo * length(x)^(-0.2)
}
bw.nrd <- function(x) {
    if (length(x) < 2)
        stop("need at least 2 data points")
    hi <- sd(x)
    lo <- min(hi, IQR(x) / 1.34)
    if (lo == 0) {
        if (hi != 0) lo <- hi
        else if (abs(x[1]) != 0) lo <- abs(x[1])
        else lo <- 1
    }
    1.06 * lo * length(x)^(-0.2)
}

## Bandwidth selectors after stats/R/bandwidths.R and stats/src/bandwidths.c
## (copyright W. N. Venables, B. D. Ripley and R Core Team).
bw_pair_cnts <- function(x, nb, binned) {
    bad <- which(!is.finite(x))[1L]
    if (!is.na(bad)) stop(sprintf("non-finite x[%d] in bandwidth calculation", bad))
    d <- (max(x) - min(x)) * 1.01 / nb
    if (d == 0) stop("data are constant in bandwidth calculation")
    if (min(x) / d < -2147483648 || max(x) / d > 2147483647)
        x <- x - min(x)
    bins <- trunc(x / d)
    counts <- as.double(tabulate(as.integer(bins - min(bins) + 1), nb))
    used <- which(counts > 0)
    pairs <- numeric(nb)
    pairs[1L] <- sum(counts * (counts - 1)) / 2
    for (i in seq_along(used)) {
        j <- used[seq_len(i - 1L)]
        if (length(j)) {
            offset <- used[i] - j + 1L
            pairs[offset] <- pairs[offset] + counts[used[i]] * counts[j]
        }
    }
    list(d, pairs)
}

.bw_sum <- function(n, d, cnt, h, kind) {
    i <- which(cnt > 0)
    z <- (((i - 1L) * d) / h)^2
    keep <- z < 1000
    cnt <- cnt[i[keep]]
    z <- z[keep]
    if (kind == "ucv") {
        s <- sum(cnt * (exp(-z/4) - sqrt(8) * exp(-z/2)))
        return((0.5 + s/n) / (n * h * sqrt(pi)))
    }
    if (kind == "bcv") {
        s <- sum(cnt * exp(-z/4) * (z^2 - 12*z + 12))
        return((1 + s/(32*n)) / (2*n*h*sqrt(pi)))
    }
    if (kind == "phi4") {
        s <- sum(cnt * exp(-z/2) * (z^2 - 6*z + 3))
        return((2*s + 3*n) / (n*(n-1)*h^5*sqrt(2*pi)))
    }
    s <- sum(cnt * exp(-z/2) * (z^3 - 15*z^2 + 45*z - 15))
    (2*s - 15*n) / (n*(n-1)*h^7*sqrt(2*pi))
}
bw.SJ <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                  method = c("ste", "dpi"), tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    method <- match.arg(method)

    SDh <- function(h) .bw_sum(n, d, cnt, h, "phi4")
    TDh <- function(h) .bw_sum(n, d, cnt, h, "phi6")

    Z <- bw_pair_cnts(x, nb, n > nb/2)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    scale <- min(sd(x), IQR(x)/1.349)
    a <- 1.24 * scale * n^(-1/7)
    b <- 1.23 * scale * n^(-1/9)
    c1 <- 1/(2*sqrt(pi)*n)
    TD  <- -TDh(b)
    if(!is.finite(TD) || TD <= 0)
        stop("sample is too sparse to find TD", domain = NA)
    if(method == "dpi")
        res <- (c1/SDh((2.394/(n * TD))^(1/7)))^(1/5)
    else {
        if(bnd.Miss <- missing(lower) || missing(upper)) {
            ## only used for  lower & upper  defaults :
            hmax <- 1.144 * scale * n^(-1/5)
        }
        alph2 <- 1.357*(SDh(a)/TD)^(1/7)
        if(!is.finite(alph2))
            stop("sample is too sparse to find alph2", domain  = NA)
        itry <- 1L
        fSD <- function(h) ( c1 / SDh(alph2 * h^(5/7)) )^(1/5) - h
	while (fSD(lower) * fSD(upper) > 0) {
	    if(itry > 99L || !bnd.Miss) # 1.2 ^ 99 = 69'014'979 .. enough
		stop("no solution in the specified range of bandwidths")
	    if(itry %% 2) upper <- upper * 1.2 else lower <- lower / 1.2
	    if(getOption("verbose"))
		message(gettextf("increasing bw.SJ() search interval (%d) to [%.4g,%.4g]",
                                 itry, lower, upper), domain = NA)
	    itry <- itry + 1L
	}
        res <- uniroot(fSD, c(lower, upper), tol = tol)$root
    }
    res
}


bw.ucv <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                   tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    hmax <- 1.144 * sqrt(var(x)) * n^(-1/5)
    Z <- bw_pair_cnts(x, nb, n > nb/2)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    fucv <- function(h) .bw_sum(n, d, cnt, h, "ucv")
    h <- optimize(fucv, c(lower, upper), tol = tol)$minimum
    if(h < lower+tol || h > upper-tol)
        warning("minimum occurred at one end of the range")
    h
}

bw.bcv <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                   tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    hmax <- 1.144 * sqrt(var(x)) * n^(-1/5)
    Z <- bw_pair_cnts(x, nb, n > nb/2)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    fbcv <- function(h) .bw_sum(n, d, cnt, h, "bcv")
    h <- optimize(fbcv, c(lower, upper), tol = tol)$minimum
    if(h < lower+tol || h > upper-tol)
        warning("minimum occurred at one end of the range")
    h
}

