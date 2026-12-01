## GNU's validUTF8/validEnc lattice — the primitives answer strictly
## over the authoritative bytes; no R-level shadow.

# GNU's jitter exactly — the noise scale derived from the rounded unique
# spacing exactly as the arrangement arranges.
jitter <- function(x, factor = 1, amount = NULL) {
    if (length(x) == 0L) return(x)
    if (!is.numeric(x)) stop("'x' must be numeric")
    z <- diff(r <- range(xf <- x[is.finite(x)]))
    if (z == 0) z <- abs(r[1])
    if (z == 0) z <- 1
    if (is.null(amount)) {
        d <- diff(xx <- unique(sort(round(xf, 3 - floor(log10(z))))))
        d <- if (length(d)) min(d) else if (xx[1] != 0) xx[1] / 10 else z / 10
        amount <- factor / 5 * abs(d)
    } else if (amount == 0) {
        amount <- factor * (z / 50)
    }
    x + amount * stats::runif(length(x), -1, 1)
}
