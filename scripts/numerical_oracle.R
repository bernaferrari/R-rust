# Capture platform-sensitive inputs and results alongside the exact CI gates.
# Compare with the rbeta consumption, tiny-range spline and StructTS tests.
cat(R.version.string, R.version$platform, "\n")
cat("BLAS", extSoftVersion()[["BLAS"]], "LAPACK", La_version(), "\n")

# Accepted Algorithm BB proposals from src/nmath/rbeta.c. Both draws take
# exactly two uniforms. Only the first affects the returned value.
for (case in list(c(2, 5, 0.36930567779794926),
                  c(2.5, 2.5, 0.8566246498042307))) {
    a <- case[1]
    b <- case[2]
    u <- case[3]
    beta <- sqrt((a + b - 2) / (2 * a * b - (a + b)))
    v <- beta * log(u / (1 - u))
    w <- a * exp(v)
    cat("BB v, w, result", sprintf("%a", c(v, w, w / (b + w))), "\n")
}

x <- as.double(seq(as.POSIXct("2011-01-01", tz = "UTC"),
                   by = "min", length.out = 601))
y <- sin(seq_along(x) * 3 * pi / 180)
s <- smooth.spline(x, y)
cat("spline input", sprintf("%a", y), "\n")
cat("spline lambda, criterion", sprintf("%.17g", c(s$lambda, s$cv.crit)), "\n")

air <- AirPassengers
dim(air) <- NULL
storage.mode(air) <- "double"
vx <- var(air, na.rm = TRUE) / 100
fit <- StructTS(AirPassengers, type = "BSM", init = rep(1, 4) * vx)
cat("BSM scale, coefficients, loglik", sprintf("%.17g", c(vx, fit$coef, fit$loglik)), "\n")

source("scripts/number_oracle.R", local = TRUE)

# Rank-deficient LINPACK fit from cdqrls_lm_oracle_regression. A single
# multiply-add contraction changes the residuals of this exact fit.
x <- matrix(c(0, 0, 0, 1, 2, 3), 3, 2)
z <- .Call(stats:::C_Cdqrls, x, c(1, 2, 3), 1e-7, FALSE)
cat("Cdqrls coefficients, residuals", sprintf("%a", c(z$coefficients, z$residuals)), "\n")
