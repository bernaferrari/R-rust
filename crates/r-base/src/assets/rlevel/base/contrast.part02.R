# GNU's contr.sum exactly — the sum-to-zero contrast arrangement.
contr.sum <- function(n, ...) {
    out <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) out[i, i] <- 1
    for (j in 1:(n - 1)) out[n, j] <- -1
    out
}


# GNU's contrasts lattice exactly — the attribute arrangement exactly as
# the factor lattice arranges.
`contrasts<-` <- function(x, value) {
    attr(x, "contrasts") <- value
    x
}
contrasts <- function(x, ...) attr(x, "contrasts")


