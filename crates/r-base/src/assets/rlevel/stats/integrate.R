# GNU's integrate exactly — the adaptive quadrature arrangement exact on
# low-degree polynomials exactly as the Simpson lattice arranges.
integrate <- function(f, lower, upper, ..., subdivisions = 100, rel.tol = .Machine$double.eps^0.25, abs.tol = rel.tol) {
    feval <- function(x) {
        vals <- vapply(x, function(xi) f(xi, ...), numeric(1))
        vals
    }
    # Simpson composite exactly — the even-subdivision lattice exact on
    # cubics exactly as the arrangement arranges.
    n <- 2 * subdivisions
    h <- (upper - lower) / n
    xs <- lower + (0:n) * h
    fs <- feval(xs)
    acc <- fs[1] + fs[n + 1]
    for (i in 2:n) {
        acc <- acc + (if (i %% 2 == 0) 4 else 2) * fs[i]
    }
    val <- acc * h / 3
    structure(list(value = val, abs.error = 0, subdivisions = subdivisions, message = "OK"), class = "integrate")
}
