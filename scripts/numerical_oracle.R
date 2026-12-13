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

# These exact, seeded tests share the AS 241 normal generator. Record both
# the draws and downstream stages to separate optimizer and filter rounding.
local({
    cat("AS241 quantiles", format(qnorm(c(.2, .5, .8, .999999999999, 1e-10, 1e-5)), digits = 17), "\n")
    set.seed(123)
    cat("Inversion draws", format(rnorm(10), digits = 17), "\n")
    fr <- function(p) 100 * (p[2] - p[1]^2)^2 + (1 - p[1])^2
    set.seed(123)
    sad <- optim(c(-1.2, 1), fr, method = "SANN",
                 control = list(maxit = 200, temp = 10, tmax = 10))
    cat("SANN default", format(sad$par, digits = 17), format(sad$value, digits = 17),
        sad$counts, sad$convergence, format(runif(1), digits = 17), "\n")
    z <- c(1.2, 2.1, 1.7, 2.8, 3.2, 2.6, 3.4, 2.9, 3.8, 3.1)
    cat("Optimizer mean, sum/n", sprintf("%a", c(mean(z), sum(z)/10)), "\n")

    set.seed(42)
    w <- rWishart(2, 5, diag(3))
    cat("Wishart first column", sprintf("%.17g", w[,1,1]), "\n")
    set.seed(42)
    u <- matrix(rnorm(200), 100, 2)
    y <- filter(u, filter = 0.8, "recursive")
    est <- ar(y, aic = FALSE, order.max = 2)
    xpred <- predict(est, n.ahead = 100, se.fit = FALSE)
    cat("VAR innovations", sprintf("%a", u), "\n")
    cat("VAR first filter samples, means", sprintf("%a", c(y[1:6, ], est$x.mean)), "\n")
    centered <- sweep(as.matrix(y), 2L, colMeans(y), check.margin = FALSE)
    covariance <- acf(centered, type = "cov", plot = FALSE, lag.max = 2, na.action = na.pass)
    cat("VAR covariance", sprintf("%a", aperm(covariance$acf, 3:1)), "\n")
    cat("VAR coefficients", sprintf("%a", est$ar), "\n")
    cat("VAR regression", format(est$ar[1,1,1], digits = 15),
        format(est$ar[1,2,2], digits = 15), format(est$ar[2,1,1], digits = 15),
        format(range(xpred), digits = 15), "\n")
})

# Studentized range. Separate log weights from the infinite-df integral.
local({
    df <- c(3, 10, 50, 200, 10000, 1e6)
    cat("Tukey lgamma", sprintf("%.17g", lgamma(df / 2)), "\n")
    for (n in c(2, 5, 15)) {
        for (d in df) {
            cat("Tukey p", n, d, sprintf("%.17g", ptukey(c(.2, 1, 3, 5, 8), n, d)), "\n")
            cat("Tukey q", n, d, sprintf("%.17g", qtukey(c(.25, .5, .95, .99), n, d)), "\n")
        }
    }
})

# The last eigenvalues can straddle zero differently on fused and
# non-fused BLAS builds, changing the number of dimensions returned.
local({
    record <- function(label, d) {
        for (add in c(FALSE, TRUE)) {
            fit <- cmdscale(d, k = 1L, add = add, eig = TRUE)
            cat("cmdscale", label, add, sprintf("%.17g", fit$ac), sum(fit$eig > 0),
                sprintf("%.17g", fit$eig), "\n")
        }
    }
    distances <- as.matrix(eurodist)
    for (n in c(4:14, 21)) {
        record(n, as.dist(distances[seq_len(n), seq_len(n)]))
    }
    record("double", eurodist * 2)
    record("half", eurodist / 2)
    record("cars", dist(cars[1:8, ]))
    record("city", dist(USArrests[1:10, ], method = "manhattan"))
    record("triangle", as.dist(matrix(c(0,1,3, 1,0,1, 3,1,0), 3)))
    record("square", dist(rbind(c(0,0), c(1,0), c(0,1), c(1,1)), method = "manhattan"))
    record("line", dist(1:4))
    record("econ", as.dist(matrix(c(0,1,2,3, 1,0,4,5, 2,4,0,9, 3,5,9,0), 4)))
    record("rand", as.dist(matrix(c(0,7,2,1, 7,0,2,3, 2,2,0,8, 1,3,8,0), 4)))
})
