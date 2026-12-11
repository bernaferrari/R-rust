# determinant for small square matrices — Gaussian elimination with pivot
# discipline exactly as the product-of-pivots arranges
det <- function(x, ...) {
    n <- nrow(x)
    m <- ncol(x)
    if (n != m) stop("'x' must be a square matrix")
    if (n == 0L) return(1)
    if (is.complex(x))
        stop("'determinant' not currently defined for complex matrices")
    a <- matrix(as.numeric(x), n, m)
    sign <- 1
    result <- 1
    for (col in 1:n) {
        pivot <- 0
        finite_seen <- FALSE
        prow <- col
        for (row in col:n) {
            av <- abs(a[row, col])
            if (!is.na(av)) finite_seen <- TRUE
            if (!is.na(av) && av > pivot) {
                pivot <- av
                prow <- row
            }
        }
        if (pivot == 0) return(if (finite_seen) 0 else NA_real_)
        if (prow != col) {
            tmp <- a[prow, ]
            a[prow, ] <- a[col, ]
            a[col, ] <- tmp
            sign <- -sign
        }
        result <- result * a[col, col]
        for (row in (col + 1):n) {
            if (row <= n) {
                factor <- a[row, col] / a[col, col]
                a[row, ] <- a[row, ] - factor * a[col, ]
            }
        }
    }
    sign * result
}




determinant <- function(x, logarithm = TRUE, ...) UseMethod("determinant")

# GNU's determinant.matrix exactly — the logarithmic modulus carries the
# logarithm attribute and the sign rides as a separate component classed
# as "det".
determinant.matrix <- function(x, logarithm = TRUE, ...) {
    d <- det(x, ...)
    modulus <- if (logarithm) log(abs(d)) else abs(d)
    attr(modulus, "logarithm") <- logarithm
    sign <- if (!is.na(d) && d < 0) -1L else 1L
    structure(list(modulus = modulus, sign = sign), class = "det")
}
