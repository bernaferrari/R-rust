# GNU's dist exactly as dist.R and distance.c arrange: partial method
# matching over the six metrics, NA (but not NaN) pairs excluded and the
# metric rescaled by nc/count, binary counting discordant non-zero pairs,
# and the dist attributes carrying the call and Minkowski exponent.
dist <- function(x, method = "euclidean", diag = FALSE, upper = FALSE, p = 2) {
    if(!is.na(pmatch(method, "euclidian")))
        method <- "euclidean"
    METHODS <- c("euclidean", "maximum", "manhattan", "canberra", "binary", "minkowski")
    method <- pmatch(method, METHODS)
    if(is.na(method)) stop("invalid distance method")
    if(method == -1) stop("ambiguous distance method")
    x <- as.matrix(x)
    N <- nrow(x)
    nc <- ncol(x)
    if(method == 6L && (!is.finite(p) || p <= 0)) stop("distance(): invalid p")
    d <- numeric(N * (N - 1) / 2)
    if(N >= 2L) {
        k <- 1L
        for (j in 1:(N - 1L)) {
            for (i in (j + 1L):N) {
                xi <- x[i, ]; xj <- x[j, ]
                ## GNU's both_non_NA: NA excluded, NaN retained.
                ok <- (!is.na(xi) | is.nan(xi)) & (!is.na(xj) | is.nan(xj))
                a <- xi[ok]; b <- xj[ok]
                count <- length(a)
                if(method == 1L) {
                    dev <- a - b; dev <- dev[!is.nan(dev)]
                    count <- length(dev); dist <- sum(dev * dev)
                    if(count == 0L) d[k] <- NA_real_
                    else {
                        if(count != nc) dist <- dist / (count / nc)
                        d[k] <- sqrt(dist)
                    }
                } else if(method == 2L) {
                    dev <- abs(a - b); dev <- dev[!is.nan(dev)]
                    count <- length(dev)
                    d[k] <- if(count == 0L) NA_real_ else max(dev)
                } else if(method == 3L) {
                    dev <- abs(a - b); dev <- dev[!is.nan(dev)]
                    count <- length(dev); dist <- sum(dev)
                    if(count == 0L) d[k] <- NA_real_
                    else {
                        if(count != nc) dist <- dist / (count / nc)
                        d[k] <- dist
                    }
                } else if(method == 4L) {
                    sumv <- abs(a) + abs(b); diff <- abs(a - b)
                    hit <- sumv > .Machine$double.xmin | diff > .Machine$double.xmin
                    dev <- diff[hit] / sumv[hit]
                    ## GNU's Inf limit: a non-finite diff equal to sum counts as 1.
                    inf <- is.nan(dev) & !is.finite(diff[hit]) & diff[hit] == sumv[hit]
                    dev[inf] <- 1
                    dev <- dev[!is.nan(dev)]
                    count <- length(dev); dist <- sum(dev)
                    if(count == 0L) d[k] <- NA_real_
                    else {
                        if(count != nc) dist <- dist / (count / nc)
                        d[k] <- dist
                    }
                } else if(method == 5L) {
                    ## binary: non-finite pairs warn and drop out of `total`.
                    finite <- is.finite(a) & is.finite(b)
                    if(any(!finite)) warning("treating non-finite values as NA")
                    a <- a[finite]; b <- b[finite]
                    total <- length(a)
                    nz <- a != 0 | b != 0
                    count <- sum(nz)
                    discord <- sum(nz & !(a != 0 & b != 0))
                    d[k] <- if(total == 0L) NA_real_ else if(count == 0L) 0 else discord / count
                } else {
                    dev <- a - b; dev <- dev[!is.nan(dev)]
                    count <- length(dev); dist <- sum(abs(dev)^p)
                    if(count == 0L) d[k] <- NA_real_
                    else {
                        if(count != nc) dist <- dist / (count / nc)
                        d[k] <- dist^(1 / p)
                    }
                }
                k <- k + 1L
            }
        }
    }
    attrs <- if(method == 6L)
        list(Size = N, Labels = dimnames(x)[[1L]], Diag = diag, Upper = upper,
             method = METHODS[method], p = p, call = match.call(), class = "dist")
    else
        list(Size = N, Labels = dimnames(x)[[1L]], Diag = diag, Upper = upper,
             method = METHODS[method], call = match.call(), class = "dist")
    attributes(d) <- attrs
    d
}

