# GNU's contr.poly exactly — orthogonal polynomials over 1:n built by
# Gram-Schmidt on the powers with unit-norm columns and positive leading
# coefficients, supporting character level vectors and contrasts = FALSE.
contr.poly <- function(n, scores = 1:n, contrasts = TRUE, sparse = FALSE) {
    make.poly <- function(n, scores) {
        y <- scores - mean(scores)
        X <- outer(y, seq_len(n) - 1, "^")
        QR <- qr(X)
        z <- QR$qr
        z <- z * (row(z) == col(z))
        raw <- qr.qy(QR, z)
        Z <- sweep(raw, 2L, apply(raw, 2L, function(x) sqrt(sum(x^2))), "/", check.margin = FALSE)
        colnames(Z) <- paste0("^", 1L:n - 1L)
        Z
    }
    if (is.numeric(n) && length(n) == 1L) {
        levs <- seq_len(n)
    } else {
        levs <- n
        n <- length(levs)
    }
    if (n < 2L)
        stop(gettextf("contrasts not defined for %d degrees of freedom", n - 1L), domain = NA)
    if (n > 95L)
        stop(gettextf("orthogonal polynomials cannot be represented accurately enough for %d degrees of freedom", n - 1L), domain = NA)
    if (length(scores) != n)
        stop("'scores' argument is of the wrong length")
    if (!is.numeric(scores) || anyDuplicated(scores))
        stop("'scores' must all be different numbers")
    contr <- make.poly(n, scores)
    if (contrasts) {
        dn <- colnames(contr)
        dn[2L:min(4L, n)] <- c(".L", ".Q", ".C")[1L:min(3L, n - 1L)]
        colnames(contr) <- dn
        contr <- contr[, -1L, drop = FALSE]
    } else {
        contr[, 1L] <- 1
        contr
    }
    contr
}


