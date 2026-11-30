# GNU's constrOptim exactly — the logarithmic-barrier outer loop over
# the inner optim arrangement.
constrOptim <- function(theta, f, grad, ui, ci, mu = 0.0001, control = list(),
                        method = if (is.null(grad)) "Nelder-Mead" else "BFGS",
                        outer.iterations = 100, outer.eps = 0.00001, ..., hessian = FALSE) {
    R <- function(theta, theta.old, ...) {
        ui.theta <- ui %*% theta
        gi <- ui.theta - ci
        if (any(gi < 0)) return(NaN)
        gi.old <- ui %*% theta.old - ci
        bar <- sum(gi.old * log(gi) - ui.theta)
        if (!is.finite(bar)) bar <- -Inf
        f(theta, ...) - mu * bar
    }
    if (any(ui %*% theta - ci <= 0))
        stop("initial value is not in the interior of the feasible region")
    obj <- f(theta, ...)
    r <- R(theta, theta, ...)
    theta.old <- theta
    fun <- function(theta, ...) R(theta, theta.old, ...)
    s.mu <- sign(mu)
    a <- NULL
    for (i in seq_len(outer.iterations)) {
        obj.old <- obj
        r.old <- r
        theta.old <- theta
        a <- optim(theta.old, fun, control = control,
                   method = method, hessian = hessian, ...)
        r <- a$value
        if (is.finite(r) && is.finite(r.old) &&
            abs(r - r.old) < (1e-3 + abs(r)) * outer.eps) break
        theta <- a$par
        obj <- f(theta, ...)
        if (s.mu * obj > s.mu * obj.old) break
    }
    a$outer.iterations <- i
    a$barrier.value <- r
    a
}


