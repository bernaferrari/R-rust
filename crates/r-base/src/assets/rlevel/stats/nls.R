# GNU's default nls arrangement — weighted Gauss-Newton iteration through
# numericDeriv gradients, QR increments, step-halving descent, and the
# convergence ratio used by C_nls_iter. This is an R-level rendering of
# nlsModel plus nls_iter rather than a simplified linear solve.
nls <- function(formula, data, start, control = list(), trace = FALSE,
                weights, algorithm = "default", ...) {
    fenv <- attr(formula, ".Environment")
    if (is.null(fenv)) fenv <- parent.frame()
    env <- new.env(parent = fenv)
    if (!missing(data) && is.list(data)) {
        for (nm in names(data)) assign(nm, data[[nm]], envir = env)
    }
    theta <- names(start)
    vals <- as.numeric(unlist(start))
    names(vals) <- theta
    for (i in seq_along(theta)) assign(theta[i], vals[i], envir = env)

    lhs <- eval(formula[[2L]], envir = env)
    n <- length(lhs)
    wts <- if (missing(weights)) rep_len(1, n) else eval(substitute(weights), envir = env)
    if (length(wts) != n) wts <- rep_len(wts, n)
    if (any(wts < 0 | is.na(wts)))
        stop("missing or negative weights not allowed")
    swts <- sqrt(wts)

    ctrl <- nls.control()
    if (!missing(control)) {
        control <- as.list(control)
        ctrl[names(control)] <- control
    }
    npar <- length(vals)

    assign_pars <- function(newPars) {
        vals <<- as.numeric(newPars)
        for (i in seq_along(theta)) assign(theta[i], vals[i], envir = env)
    }

    eval_model <- function() {
        rhs <- numericDeriv(formula[[3L]], theta, env)
        gradient <- attr(rhs, "gradient")
        resid <- swts * (lhs - rhs)
        dev <- sum(resid^2)
        QR <- qr(swts * gradient)
        list(rhs = rhs, gradient = gradient, resid = resid,
             deviance = dev, QR = QR)
    }

    state <- eval_model()
    conv_crit <- function() {
        rr <- qr.qty(state$QR, c(state$resid))
        tail <- if (length(rr) > npar) rr[-(1L:npar)] else numeric()
        sqrt(sum(rr[1L:npar]^2) / sum(tail^2))
    }

    trace_line <- function() {
        d <- getOption("digits")
        devtxt <- formatC(state$deviance, digits = d, flag = "#")
        width <- d + 4L
        pad <- max(0, width - nchar(devtxt))
        partxt <- paste(vapply(vals, format, ""), collapse = " ")
        cat(paste0(devtxt, paste(rep.int(" ", pad), collapse = "")),
            sprintf(" (%.2e): par = (%s)\n", conv_crit(), partxt), sep = "")
    }

    if (trace) trace_line()
    fac <- 1
    converged <- FALSE
    iter <- 0L
    for (iter in seq_len(ctrl$maxiter)) {
        convNew <- conv_crit()
        if (convNew <= ctrl$tol) {
            converged <- TRUE
            break
        }
        incr <- qr.coef(state$QR, state$resid)
        old_dev <- state$deviance
        accepted <- FALSE
        while (fac >= ctrl$minFactor) {
            trial <- vals + fac * as.numeric(incr)
            assign_pars(trial)
            trial_state <- eval_model()
            if (trial_state$deviance <= old_dev) {
                state <- trial_state
                accepted <- TRUE
                fac <- min(2 * fac, 1)
                break
            }
            fac <- fac / 2
        }
        if (!accepted)
            stop(sprintf("step factor %g reduced below 'minFactor' of %g", fac, ctrl$minFactor))
        if (trace) trace_line()
    }
    if (!converged) {
        convNew <- conv_crit()
        if (convNew <= ctrl$tol) converged <- TRUE
    }
    if (!converged)
        stop(sprintf("number of iterations exceeded maximum of %d", ctrl$maxiter))

    names(vals) <- theta
    structure(list(m = list(resid = function() state$resid,
                            fitted = function() state$rhs,
                            deviance = function() state$deviance,
                            formula = function() formula,
                            getAllPars = function() vals),
                   coefficients = vals,
                   data = substitute(data),
                   weights = if (missing(weights)) NULL else wts,
                   convInfo = list(isConv = TRUE, finIter = iter - 1L, finTol = conv_crit()),
                   call = match.call(),
                   conv = TRUE),
              class = "nls")
}
coef.nls <- function(object, ...) object$coefficients
# GNU's numericDeriv exactly — forward or central differences with
# delta = abs(par) * eps (eps itself at zero), the default eps being
# sqrt(.Machine$double.eps) for forward differences exactly as the numericDeriv wrapper arranges.
numericDeriv <- function(expr, theta, rho = parent.frame(), dir = 1,
                         eps = .Machine$double.eps^(1/if (central) 3 else 2), central = FALSE) {
    dir <- rep_len(dir, length(theta))
    val <- eval(expr, rho)
    ans <- as.numeric(val)
    grad <- matrix(0, length(ans), length(theta))
    for (ti in seq_along(theta)) {
        nm <- theta[ti]
        x0 <- as.numeric(get(nm, envir = rho))
        xx <- abs(x0[1L])
        delta <- if (xx == 0) eps else xx * eps
        direction <- if (length(dir) >= ti) dir[ti] else dir[1L]
        assign(nm, x0 + direction * delta, envir = rho)
        plus <- as.numeric(eval(expr, rho))
        if (central) {
            assign(nm, x0 - direction * delta, envir = rho)
            minus <- as.numeric(eval(expr, rho))
            grad[, ti] <- direction * (plus - minus) / (2 * delta)
        } else {
            grad[, ti] <- direction * (plus - ans) / delta
        }
        assign(nm, x0, envir = rho)
    }
    attr(val, "gradient") <- grad
    val
}
