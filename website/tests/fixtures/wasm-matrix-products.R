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

# A redundant predictor must move to the end without changing fitted values.
x <- as.double(1:50)
X <- cbind(1, x, 2*x, x^2)
fit <- lm.fit(X, 7 + 2*x - x^2)
q <- qr(X)
stopifnot(identical(q$rank, 3L), identical(q$pivot, c(1L,2L,4L,3L)),
          identical(fit$rank, q$rank), identical(fit$qr$pivot, q$pivot),
          is.na(fit$coefficients[3]), max(abs(fit$residuals)) < 1e-9)

# Pairwise distances rescale partial observations and omit empty pairs.
z <- rbind(c(0,0), c(3,4), c(NA,4), c(NA,NA))
d <- as.numeric(dist(z))
stopifnot(d[1]==5, abs(d[2] - sqrt(32)) < 1e-12, is.na(d[3]),
          d[4]==0, is.na(d[5]), is.na(d[6]))

# Check both symmetric solvers without depending on eigenvector signs.
j <- as.double(seq_len(144))
M <- matrix(((j*j + 31*j) %% 65537) / 32768 - 1, 12)
S <- crossprod(M) + diag(12)
e <- eigen(S, symmetric=TRUE)
v <- eigen(S, symmetric=TRUE, only.values=TRUE)$values
stopifnot(max(abs(e$values - v)) < 1e-10,
          max(abs(crossprod(e$vectors) - diag(12))) < 1e-10,
          max(abs(S %*% e$vectors - e$vectors %*% diag(v))) < 1e-9)

# GNU R gives the same robust fit with different hat-matrix statistics.
x <- seq(-1, 1, length.out=47)
y <- x^2 + sin(x*8) + cos(x*27)/10
a <- loess(y ~ x, family="symmetric")
b <- loess(y ~ x, family="symmetric", control=loess.control(statistics="exact"))
cfit <- loess(y ~ x, family="symmetric", control=loess.control(trace.hat="approximate"))
stopifnot(max(abs(a$fitted - b$fitted)) < 1e-10,
          max(abs(a$fitted - cfit$fitted)) < 1e-10,
          max(abs(c(a$s, b$s, cfit$s) - c(0.6565075, 0.6563876, 0.6528264))) < 1e-7)
cat("matrix checks passed\n")
