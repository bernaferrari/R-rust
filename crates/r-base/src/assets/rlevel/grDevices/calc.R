# GNU's nclass lattice exactly — the bin-count arrangements exactly as
# the histogram default arrangements compute them.
nclass.Sturges <- function(x) ceiling(log2(length(x))) + 1
nclass.scott <- function(x) {
    h <- 3.5 * sqrt(stats::var(x)) * length(x)^(-1 / 3)
    if (h > 0) ceiling(diff(range(x)) / h) else 1L
}
nclass.FD <- function(x) {
    h <- 2 * stats::IQR(x) * length(x)^(-1 / 3)
    if (h > 0) ceiling(diff(range(x)) / h) else 1L
}
