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
    if (missing(start)) {
        rhs_expr <- formula[[3L]]
        if (is.call(rhs_expr)) {
            fn <- tryCatch(eval(rhs_expr[[1L]], envir = fenv), error = function(e) NULL)
            if (inherits(fn, "selfStart")) {
                start <- getInitial(formula, if (missing(data)) env else data)
            }
        }
        if (missing(start)) {
            varNames <- all.vars(formula[[3L]])
            known <- if (!missing(data) && is.list(data)) names(data) else character()
            pnames <- varNames[!varNames %in% known &
                               !vapply(varNames, exists, NA, envir = fenv, inherits = TRUE)]
            if (!length(pnames))
                stop("cannot determine starting values")
            start <- as.list(rep.int(1, length(pnames)))
            names(start) <- pnames
        }
    }
    theta <- names(start)
    if (!length(theta) ||
        (!missing(data) && is.list(data) && !length(setdiff(theta, names(data)))))
        stop("no parameters to fit")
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
    algorithm <- match.arg(algorithm, c("default", "plinear", "port"))

    assign_pars <- function(newPars) {
        vals <<- as.numeric(newPars)
        for (i in seq_along(theta)) assign(theta[i], vals[i], envir = env)
    }

    if (algorithm == "plinear") {
        eval_plinear <- function() {
            rhs <- eval(formula[[3L]], envir = env)
            if (is.null(attr(rhs, "gradient"))) {
                rhs <- numericDeriv(formula[[3L]], theta, env)
            }
            p1 <- NCOL(rhs)
            QR.rhs <- qr(swts * rhs)
            lin <- qr.coef(QR.rhs, swts * lhs)
            resid <- qr.resid(QR.rhs, swts * lhs)
            dev <- sum(resid^2)
            grad <- attr(rhs, "gradient")
            dimGrad <- dim(grad)
            marg <- length(dimGrad)
            ddot <- if (marg <= 1L) {
                function(A, b) A %*% b
            } else if (marg == 2L) {
                if (p1 == 1L) function(A, b) as.matrix(A * b)
                else function(A, b) A %*% b
            } else {
                function(A, b) apply(A, MARGIN = 3L, FUN = `%*%`, b)
            }
            dtdot <- if (marg <= 1L) {
                function(A, b) t(A) %*% b
            } else if (marg == 2L) {
                if (p1 == 1L) function(A, b) t(b) %*% A
                else function(A, b) t(A) %*% b
            } else {
                function(A, b) apply(A, MARGIN = c(2L, 3L), FUN = `%*%`, b)
            }
            topzero <- double(p1)
            cc <- c(topzero, qr.qty(QR.rhs, swts * lhs)[-(1L:p1)])
            rr <- qr.qy(QR.rhs, cc)
            B <- qr.qty(QR.rhs, swts * ddot(grad, lin))
            B[1L:p1, ] <- dtdot(swts * grad, rr)
            R <- t(qr.R(QR.rhs)[1L:p1, ])
            if (p1 == 1L) B[1L, ] <- B[1L, ] / c(R)
            else B[1L:p1, ] <- forwardsolve(R, B[1L:p1, ])
            QR.B <- qr(B)
            rrB <- qr.qty(QR.B, cc)
            p_total <- p1 + npar
            conv_val <- sqrt(((n - p_total) / p_total) *
                             sum(rrB[1L:npar]^2) / sum(rrB[-(1L:npar)]^2))
            fitted <- if (is.matrix(rhs)) as.numeric(rhs %*% lin) else as.numeric(rhs * lin)
            list(rhs = fitted, raw_rhs = rhs, ddot = ddot, gradient = grad,
                 resid = resid, deviance = dev, QR = QR.B, cc = cc, lin = lin,
                 conv = conv_val, singular = QR.rhs$rank < p1)
        }
        state <- eval_plinear()
        conv_crit <- function() state$conv
        step_incr <- function() qr.solve(state$QR, state$cc)
        eval_model <- eval_plinear
    } else {
        eval_model <- function() {
            rhs <- eval(formula[[3L]], envir = env)
            if (is.null(attr(rhs, "gradient"))) {
                rhs <- numericDeriv(formula[[3L]], theta, env)
            }
            gradient <- attr(rhs, "gradient")
            resid <- swts * (lhs - rhs)
            dev <- sum(resid^2)
            QR <- qr(swts * gradient)
            list(rhs = rhs, gradient = gradient, resid = resid,
                 deviance = dev, QR = QR, singular = FALSE)
        }
        state <- eval_model()
        conv_crit <- function() {
            rr <- qr.qty(state$QR, c(state$resid))
            tail <- if (length(rr) > npar) rr[-(1L:npar)] else numeric()
            sqrt(sum(rr[1L:npar]^2) / sum(tail^2))
        }
        step_incr <- function() qr.coef(state$QR, state$resid)
    }

    trace_line <- function() {
        d <- getOption("digits")
        devtxt <- formatC(state$deviance, digits = d, flag = "#")
        width <- d + 4L
        pad <- max(0, width - nchar(devtxt))
        shown <- if (algorithm == "plinear") c(vals, state$lin) else vals
        partxt <- paste(vapply(shown, format, ""), collapse = " ")
        cat(paste0(devtxt, paste(rep.int(" ", pad), collapse = "")),
            sprintf(" (%.2e): par = (%s)\n", conv_crit(), partxt), sep = "")
    }

    if (trace) trace_line()
    fac <- 1
    converged <- FALSE
    stop_code <- 0L
    stop_msg <- "converged"
    iter <- 0L
    for (iter in seq_len(ctrl$maxiter)) {
        convNew <- conv_crit()
        if (is.finite(convNew) && convNew <= ctrl$tol) {
            converged <- TRUE
            break
        }
        incr <- step_incr()
        old_vals <- vals
        old_dev <- state$deviance
        accepted <- FALSE
        while (fac >= ctrl$minFactor) {
            trial <- old_vals + fac * as.numeric(incr)
            assign_pars(trial)
            trial_state <- eval_model()
            if (!isTRUE(trial_state$singular) &&
                is.finite(trial_state$deviance) &&
                trial_state$deviance <= old_dev) {
                state <- trial_state
                accepted <- TRUE
                fac <- min(2 * fac, 1)
                break
            }
            fac <- fac / 2
        }
        if (!accepted) {
            assign_pars(old_vals)
            stop_code <- 2L
            stop_msg <- sprintf("step factor %g reduced below 'minFactor' of %g", fac, ctrl$minFactor)
            if (isTRUE(ctrl$warnOnly)) {
                warning(stop_msg)
                break
            }
            stop(stop_msg)
        }
        if (trace) trace_line()
    }
    if (!converged && stop_code == 0L) {
        convNew <- conv_crit()
        if (is.finite(convNew) && convNew <= ctrl$tol) converged <- TRUE
    }
    if (!converged && stop_code == 0L) {
        stop_code <- 1L
        stop_msg <- sprintf("number of iterations exceeded maximum of %d", ctrl$maxiter)
        if (isTRUE(ctrl$warnOnly)) {
            warning(stop_msg)
        } else {
            stop(stop_msg)
        }
    }

    names(vals) <- theta
    all_pars <- if (algorithm == "plinear") c(vals, c(.lin = state$lin)) else vals
    rmat_fn <- if (algorithm == "plinear") {
        function() qr.R(qr(swts * cbind(state$ddot(state$gradient, state$lin), state$raw_rhs)))
    } else {
        function() qr.R(state$QR)
    }
    predict_fn <- function(newdata = list(), qr = FALSE) {
        pred <- eval(formula[[3L]], as.list(newdata), env)
        if (algorithm == "plinear") {
            if (is.matrix(pred)) as.numeric(pred %*% state$lin) else as.numeric(pred * state$lin)
        } else {
            as.numeric(pred)
        }
    }
    structure(list(m = list(resid = function() state$resid,
                            fitted = function() state$rhs,
                            deviance = function() state$deviance,
                            formula = function() formula,
                            lhs = function() lhs,
                            gradient = function() state$gradient,
                            conv = function() conv_crit(),
                            incr = function() step_incr(),
                            getPars = function() vals,
                            getAllPars = function() all_pars,
                            getEnv = function() env,
                            Rmat = rmat_fn,
                            predict = predict_fn),
                   coefficients = all_pars,
                   data = substitute(data),
                   weights = if (missing(weights)) NULL else wts,
                   convInfo = list(isConv = converged, finIter = iter - 1L, finTol = conv_crit(),
                                   stopCode = stop_code, stopMessage = stop_msg),
                   control = ctrl,
                   call = match.call(),
                   conv = converged),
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
    dval <- dim(val)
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
    if (!is.null(dval)) dim(grad) <- c(dval, length(theta))
    attr(val, "gradient") <- grad
    val
}
