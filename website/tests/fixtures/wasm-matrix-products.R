# Rectangular operands exercise full tiles and leftover rows and columns.
x <- matrix(as.double(seq_len(35)) - 12.5, nrow=5)
y <- matrix(as.double(seq_len(42)) / 8, nrow=7)
z <- x %*% y
stopifnot(identical(dim(z), c(5L, 6L)),
          identical(z, crossprod(t(x), y)),
          identical(z, tcrossprod(x, t(y))),
          identical(crossprod(x), t(x) %*% x),
          identical(tcrossprod(x), x %*% t(x)))
# Check the inner-block boundary and the order of the additions.
a <- c(2^54, 1, -2^54, rep(0, 1021), 3)
stopifnot(identical(as.numeric(a %*% rep(1, 1025)), 3))
# Distinct NA / NaN, signed infinities and zero times infinity.
w <- cbind(c(NA_real_, NaN, Inf, -Inf, 2), rep(1, 5))
u <- w %*% c(1, 2)
stopifnot(is.na(u[1]), !is.nan(u[1]), is.nan(u[2]),
          u[3] == Inf, u[4] == -Inf, u[5] == 4, is.nan((w %*% c(0, 1))[3]))
# webR rounds the product before adding it to -1. A fused operation
# returns -2^-54 instead. Cover the 4x4 tiles and their scalar tails.
left <- matrix(rep(c(-1, 1 + 2^-27), 5), ncol = 2, byrow = TRUE)
right <- matrix(rep(c(1, 1 - 2^-27), 6), nrow = 2)
stopifnot(all(left %*% right == 0),
          all(crossprod(t(left), right) == 0),
          all(tcrossprod(left, t(right)) == 0))
cat("matrix checks passed\n")
