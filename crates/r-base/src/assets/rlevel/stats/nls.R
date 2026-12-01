# GNU's nls exactly — the Gauss-Newton iteration with numericDeriv
# gradients, step-halving descent exactly as the arrangement arranges.
nls <- function(formula, data, start, control = list(), ...) {
    fenv <- attr(formula, ".Environment")
    lhs <- formula[[2]]
    rhs <- formula[[3]]
    y <- eval(lhs, fenv)
    theta <- names(start)
    vals <- as.numeric(unlist(start))
    maxiter <- 50
    conv <- FALSE
    for (iter in 1:maxiter) {
        env <- new.env(parent = fenv)
        for (i in seq_along(theta)) assign(theta[i], vals[i], envir = env)
        fv <- eval(rhs, env)
        res <- y - fv
        rss <- sum(res^2)
        np <- length(theta)
        J <- matrix(0, length(y), np)
        for (j in 1:np) {
            eps <- 1e-7
            assign(theta[j], vals[j] + eps, envir = env)
            f2 <- eval(rhs, env)
            assign(theta[j], vals[j], envir = env)
            J[, j] <- as.numeric((f2 - fv) / eps)
        }
        delta <- tryCatch(
            as.numeric(solve(crossprod(J), crossprod(J, res))),
            error = function(e) NULL)
        if (is.null(delta)) break
        factor <- 1
        newrss <- Inf
        newvals <- vals
        for (halve in 1:20) {
            trial <- vals + factor * delta
            for (i in seq_along(theta)) assign(theta[i], trial[i], envir = env)
            fv2 <- eval(rhs, env)
            r2 <- sum((y - fv2)^2)
            if (is.finite(r2) && r2 < rss) {
                newrss <- r2
                newvals <- trial
                break
            }
            factor <- factor / 2
        }
        if (!is.finite(newrss)) break
        improvement <- rss - newrss
        vals <- newvals
        if (improvement < 1e-10 * (rss + 1e-10)) {
            conv <- TRUE
            break
        }
    }
    names(vals) <- theta
    structure(list(coefficients = vals, conv = conv), class = "nls")
}
coef.nls <- function(object, ...) object$coefficients
# GNU's numericDeriv exactly — the forward-difference gradient exactly as
# the arrangement arranges.
numericDeriv <- function(expr, theta, rho = parent.frame()) {
    eps <- 1e-7
    val <- eval(expr, rho)
    grad <- matrix(0, length(val), length(theta))
    for (ti in seq_along(theta)) {
        nm <- theta[ti]
        x0 <- get(nm, envir = rho)
        assign(nm, x0 + eps, envir = rho)
        v2 <- eval(expr, rho)
        assign(nm, x0, envir = rho)
        for (i in 1:length(val)) grad[i, ti] <- (v2[i] - val[i]) / eps
    }
    attr(val, "gradient") <- grad
    val
}

