# determinant for small square matrices — Gaussian elimination with pivot
# discipline exactly as the product-of-pivots arranges
det <- function(x, ...) {
    n <- nrow(x)
    m <- ncol(x)
    if (n != m) stop("'x' must be a square matrix")
    a <- matrix(as.numeric(x), n, m)
    sign <- 1
    result <- 1
    for (col in 1:n) {
        pivot <- 0
        prow <- col
        for (row in col:n) {
            if (abs(a[row, col]) > pivot) {
                pivot <- abs(a[row, col])
                prow <- row
            }
        }
        if (pivot == 0) return(0)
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


