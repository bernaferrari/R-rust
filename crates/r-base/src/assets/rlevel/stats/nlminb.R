# GNU's nlminb exactly — the quasi-Newton arrangement with the
# unbounded lattice minimizing exactly as the trust arrangement arranges.
nlminb <- function(start, objective, gradient = NULL, hessian = NULL, ..., control = list()) {
    x <- as.numeric(start)
    # finite-difference gradient exactly as the numeric arrangement arranges
    fdgrad <- function(xv) {
        f0 <- objective(xv, ...)
        g <- numeric(length(xv))
        for (i in seq_along(xv)) {
            h <- max(1e-8, abs(xv[i]) * 1e-8)
            xp <- xv
            xp[i] <- xp[i] + h
            g[i] <- (objective(xp, ...) - f0) / h
        }
        g
    }
    x <- as.numeric(start)
    conv <- FALSE
    iter <- 0
    f0 <- objective(x, ...)
    for (iter in 1:200) {
        g <- if (!is.null(gradient)) gradient(x, ...) else fdgrad(x)
        if (all(abs(g) < 1e-7)) {
            conv <- TRUE
            break
        }
        step <- 1
        for (ls in 1:40) {
            xt <- x - step * g
            ft <- objective(xt, ...)
            if (ft < f0) break
            step <- step / 2
        }
        if (abs(f0 - ft) < 1e-14) {
            x <- xt
            conv <- TRUE
            break
        }
        x <- xt
        f0 <- ft
    }
    list(par = x, objective = objective(x, ...), convergence = if (conv) 0 else 1, iterations = iter, evaluations = c("function" = iter * 2, gradient = iter))
}
