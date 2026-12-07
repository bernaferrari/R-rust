# GNU's nclass lattice exactly — the bin-count arrangements exactly as
# the histogram default arrangements compute them.
nclass.Sturges <- function(x) ceiling(log2(length(x))) + 1
nclass.scott <- function(x) {
    h <- 3.5 * sqrt(stats::var(x)) * length(x)^(-1 / 3)
    if (h > 0) max(1, ceiling(diff(range(x)) / h)) else 1L
}
nclass.FD <- function(x, digits = 5) {
    h <- 2 * stats::IQR(x. <- signif(x, digits = digits))
    if (h == 0) {
        x. <- sort(x.)
        al <- 1/4; al.min <- 1/512 # try quantiles 1/8, 1/16, ... 1/512
        while(h == 0 && (al <- al/2) >= al.min)
            h <- diff(stats::quantile(x., c(al, 1-al), names = FALSE)) / (1 - 2*al)
    }
    if (h == 0) ## revert to Scott's:
        h <- 3.5 * sqrt(stats::var(x))
    if (h > 0) ceiling(diff(range(x))/h * length(x)^(1/3)) else 1L
}
