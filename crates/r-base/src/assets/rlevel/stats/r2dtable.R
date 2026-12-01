r2dtable <- function(n, r, c) {
    n <- as.integer(n); r <- as.integer(r); c <- as.integer(c)
    if (length(n) != 1L || is.na(n) || n < 0L) stop("invalid argument 'n'")
    if (length(r) < 2L || anyNA(r) || any(r < 0L)) stop("invalid argument 'r'")
    if (length(c) < 2L || anyNA(c) || any(c < 0L)) stop("invalid argument 'c'")
    if (sum(as.double(r)) != sum(as.double(c))) stop("arguments 'r' and 'c' must have the same sums")
    .r2dtable(n, r, c)
}

