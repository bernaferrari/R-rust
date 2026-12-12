# GNU's arima exactly — the C cores ported verbatim into pure R: TSconv
# polynomial convolution, transPars seasonal multiplication lattice, the
# CSS recursion, and the orchestration exactly as arima.R arranges.
.arima_tsconv <- function(a, b) {
    nab <- length(a) + length(b) - 1
    ab <- numeric(nab)
    for (i in seq_along(a)) {
        for (j in seq_along(b)) {
            ab[i + j - 1] <- ab[i + j - 1] + a[i] * b[j]
        }
    }
    ab
}

.arima_transpars <- function(pin, arma, trans) {
    mp <- arma[1]; mq <- arma[2]; msp <- arma[3]; msq <- arma[4]; ns <- arma[5]
    p <- mp + ns * msp
    q <- mq + ns * msq
    params <- pin
    if (trans) {
        params <- pin
        if (mp > 0) params[1:mp] <- .arima_partrans(mp, pin)
        v <- mp + mq
        if (msp > 0) {
            sub <- pin[(v + 1):(v + msp)]
            params[(v + 1):(v + msp)] <- .arima_partrans(msp, sub)
        }
    }
    phi <- numeric(p)
    theta <- numeric(q)
    if (ns > 0) {
        if (mp > 0) phi[1:mp] <- params[1:mp]
        if (mq > 0) theta[1:mq] <- params[(mp + 1):(mp + mq)]
        for (j in seq_len(msp)) {
            idx <- (j) * ns
            phi[idx] <- phi[idx] + params[j + mp + mq]
            for (i in seq_len(mp)) {
                phi[idx + i] <- phi[idx + i] - params[i] * params[j + mp + mq]
            }
        }
        for (j in seq_len(msq)) {
            idx <- (j) * ns
            theta[idx] <- theta[idx] + params[j + mp + mq + msp]
            for (i in seq_len(mq)) {
                theta[idx + i] <- theta[idx + i] + params[i + mp] * params[j + mp + mq + msp]
            }
        }
    } else {
        if (mp > 0) phi[1:mp] <- params[1:mp]
        if (mq > 0) theta[1:mq] <- params[(mp + 1):(mp + mq)]
    }
    list(phi, theta)
}


# GNU's undoPars exactly — the forward partrans over the non-seasonal and
# seasonal AR blocks, everything else passed through.
.arima_undopars <- function(pin, arma) {
    mp <- arma[1]; mq <- arma[2]; msp <- arma[3]
    out <- pin
    if (mp > 0) out[1:mp] <- .arima_partrans(mp, pin)
    v <- mp + mq
    if (msp > 0) {
        sub <- pin[(v + 1):(v + msp)]
        out[(v + 1):(v + msp)] <- .arima_partrans(msp, sub)
    }
    out
}

# GNU's partrans exactly — the inverse partial-autocorrelation transform.
.arima_partrans <- function(p, raw) {
    # the forward transform: raw pacf-ish params into AR coefficients
    new <- numeric(p)
    work <- numeric(p)
    for (j in 1:p) {
        work[j] <- tanh(raw[j])
        new[j] <- tanh(raw[j])
    }
    if (p >= 2) {
        for (j in 2:p) {
            for (k in 1:(j - 1)) {
                work[k] <- work[k] - new[j] * new[j - k]
            }
            for (k in 1:(j - 1)) new[k] <- work[k]
        }
    }
    new
}

# GNU's LINPACK lattice exactly — dqrdc2/dqrsl ported with explicit scalar
# loops so the accumulation ordering reproduces the Fortran bit-exactly.
.blas_dnrm2 <- function(x) {
    n <- length(x)
    if (n < 1) return(0)
    if (n == 1) return(abs(x[1]))
    scale <- 0
    ssq <- 1
    for (i in 1:n) {
        xi <- x[i]
        if (xi != 0) {
            ax <- abs(xi)
            if (scale < ax) {
                ssq <- 1 + ssq * (scale / ax)^2
                scale <- ax
            } else {
                ssq <- ssq + (ax / scale)^2
            }
        }
    }
    scale * sqrt(ssq)
}
.blas_ddot <- function(x, y) {
    acc <- 0
    for (i in seq_along(x)) acc <- acc + x[i] * y[i]
    acc
}
# GNU's dqrdc2 exactly — Householder QR with deficiency column rotation.
.dqrdc2 <- function(x, n, p, tol) {
    qraux <- numeric(p)
    work1 <- numeric(p)
    work2 <- numeric(p)
    jpvt <- 1:p
    if (n > 0) {
        for (j in 1:p) {
            qraux[j] <- .blas_dnrm2(x[, j])
            work1[j] <- qraux[j]
            work2[j] <- qraux[j]
            if (work2[j] == 0) work2[j] <- 1
        }
    }
    lup <- min(n, p)
    k <- p + 1
    for (l in 1:lup) {
        repeat {
            if (l >= k || qraux[l] >= work2[l] * tol) break
            for (i in 1:n) {
                t <- x[i, l]
                if (l + 1 <= p) for (j in (l + 1):p) x[i, j - 1] <- x[i, j]
                x[i, p] <- t
            }
            i <- jpvt[l]
            t <- qraux[l]
            tt <- work1[l]
            ttt <- work2[l]
            if (l + 1 <= p) for (j in (l + 1):p) {
                jpvt[j - 1] <- jpvt[j]
                qraux[j - 1] <- qraux[j]
                work1[j - 1] <- work1[j]
                work2[j - 1] <- work2[j]
            }
            jpvt[p] <- i
            qraux[p] <- t
            work1[p] <- tt
            work2[p] <- ttt
            k <- k - 1
        }
        if (l != n) {
            nrmxl <- .blas_dnrm2(x[l:n, l])
            if (nrmxl != 0) {
                if (x[l, l] != 0) nrmxl <- abs(nrmxl) * sign(x[l, l])
                x[l:n, l] <- x[l:n, l] / nrmxl
                x[l, l] <- 1 + x[l, l]
                if (p >= l + 1) {
                    for (j in (l + 1):p) {
                        t <- -.blas_ddot(x[l:n, l], x[l:n, j]) / x[l, l]
                        x[l:n, j] <- x[l:n, j] + t * x[l:n, l]
                        if (qraux[j] != 0) {
                            tt <- 1 - (abs(x[l, j]) / qraux[j])^2
                            tt <- max(tt, 0)
                            t <- tt
                            if (abs(t) >= 1e-6) {
                                qraux[j] <- qraux[j] * sqrt(t)
                            } else {
                                qraux[j] <- .blas_dnrm2(x[(l + 1):n, j])
                                work1[j] <- qraux[j]
                            }
                        }
                    }
                }
                qraux[l] <- x[l, l]
                x[l, l] <- -nrmxl
            }
        }
    }
    k <- min(k - 1, n)
    list(x = x, k = k, qraux = qraux, jpvt = jpvt)
}
# GNU's dqrsl job=1110 exactly — qty, b, rsd, xb arrangement.
.dqrls_solve <- function(x, n, k, qraux, y) {
    ju <- min(k, n - 1)
    qty <- y
    rsd <- numeric(n)
    b <- numeric(k)
    xb <- numeric(n)
    if (ju != 0) {
        for (j in 1:ju) {
            if (qraux[j] != 0) {
                temp <- x[j, j]
                x[j, j] <- qraux[j]
                t <- -.blas_ddot(x[j:n, j], qty[j:n]) / x[j, j]
                qty[j:n] <- qty[j:n] + t * x[j:n, j]
                x[j, j] <- temp
            }
        }
        b[1:k] <- qty[1:k]
        xb[1:k] <- qty[1:k]
        kp1 <- k + 1
        if (k < n) rsd[kp1:n] <- qty[kp1:n]
        if (kp1 <= n) for (i in kp1:n) xb[i] <- 0
        for (i in 1:k) rsd[i] <- 0
        for (jj in 1:k) {
            j <- k - jj + 1
            if (x[j, j] != 0) {
                b[j] <- b[j] / x[j, j]
                if (j != 1) {
                    t <- -b[j]
                    b[1:(j - 1)] <- b[1:(j - 1)] + t * x[1:(j - 1), j]
                }
            }
        }
        for (jj in 1:ju) {
            j <- ju - jj + 1
            if (qraux[j] != 0) {
                temp <- x[j, j]
                x[j, j] <- qraux[j]
                t <- -.blas_ddot(x[j:n, j], rsd[j:n]) / x[j, j]
                rsd[j:n] <- rsd[j:n] + t * x[j:n, j]
                t <- -.blas_ddot(x[j:n, j], xb[j:n]) / x[j, j]
                xb[j:n] <- xb[j:n] + t * x[j:n, j]
                x[j, j] <- temp
            }
        }
    }
    list(b = b, rsd = rsd, qty = qty, xb = xb)
}
# GNU's dqrls driver exactly — the QR least-squares arrangement.
.linpack_lsq <- function(x, y, tol = 1e-7) {
    n <- nrow(x)
    p <- ncol(x)
    decomp <- .dqrdc2(x, n, p, tol)
    k <- decomp$k
    if (k > 0) {
        sol <- .dqrls_solve(decomp$x, n, k, decomp$qraux, y)
        b <- numeric(p)
        b[1:k] <- sol$b[1:k]
        list(coefficients = b, residuals = sol$rsd, rank = k, pivot = decomp$jpvt,
             qr = decomp$x, qraux = decomp$qraux)
    } else {
        list(coefficients = rep(0, p), residuals = y, rank = k, pivot = decomp$jpvt,
             qr = decomp$x, qraux = decomp$qraux)
    }
}

# GNU's ARIMA_CSS exactly — the conditional sum of squares recursion.
.arima_css <- function(y, arma, phi, theta, ncond) {
    n <- length(y)
    p <- length(phi)
    q <- length(theta)
    w <- y
    # differencing exactly as the C arranges: d ordinary then D seasonal
    for (i in seq_len(arma[6])) {
        for (l in n:2) w[l] <- w[l] - w[l - 1]
    }
    ns <- arma[5]
    for (i in seq_len(arma[7])) {
        if (ns >= 1) {
            for (l in n:(ns + 1)) {
                if (l > ns) w[l] <- w[l] - w[l - ns]
            }
        }
    }
    resid <- numeric(n)
    ssq <- 0
    nu <- 0
    for (l in (ncond + 1):n) {
        if (l <= n) {
            tmp <- w[l]
            if (p > 0) {
                for (j in 1:p) tmp <- tmp - phi[j] * w[l - j]
            }
            upper <- min(l - ncond - 1, q)
            if (upper >= 1) {
                for (j in 1:upper) tmp <- tmp - theta[j] * resid[l - j]
            }
            resid[l] <- tmp
            if (!is.na(tmp)) {
                nu <- nu + 1
                ssq <- ssq + tmp * tmp
            }
        }
    }
    list(ssq / nu, resid)
}

# GNU's arima exactly — the orchestration ported for the oracle lattice.
arima <- function(x, order = c(0, 0, 0), seasonal = list(order = c(0, 0, 0), period = NA),
                  xreg = NULL, include.mean = TRUE, transform.pars = TRUE,
                  fixed = NULL, init = NULL, method = c("CSS-ML", "ML", "CSS"),
                  n.cond, SSinit = c("Gardner1980", "Rossignol2011"),
                  optim.method = "BFGS", optim.control = list(), kappa = 1e6) {
    series <- deparse1(substitute(x))
    if (NCOL(x) > 1L) stop("only implemented for univariate time series")
    method <- match.arg(method, c("CSS-ML", "ML", "CSS"))
    SSinit <- match.arg(SSinit)
    SS.G <- SSinit == "Gardner1980"
    if (!is.list(seasonal)) seasonal <- list(order = seasonal)
    if (is.null(seasonal$period) || is.na(seasonal$period) || seasonal$period == 0)
        seasonal$period <- frequency(x)
    arma <- as.integer(c(order[-2], seasonal$order[-2], seasonal$period, order[2], seasonal$order[2]))
    narma <- sum(arma[1:4])
    xtsp <- tsp(as.ts(x))
    n <- length(x)
    # Delta lattice exactly as the convolution arranges
    Delta <- 1
    `%+%` <- function(a, b) .Call(C_TSconv, a, b)
    for (i in seq_len(order[2])) Delta <- Delta %+% c(1, -1)
    for (i in seq_len(seasonal$order[2])) Delta <- Delta %+% c(1, rep.int(0, seasonal$period - 1), -1)
    Delta <- -Delta[-1]
    nd <- order[2] + seasonal$order[2]
    n.used <- sum(!is.na(x)) - length(Delta)
    if (is.null(xreg)) {
        ncxreg <- 0
    } else {
        ncxreg <- ncol(xreg)
    }
    if (include.mean && nd == 0) {
        xreg <- cbind(intercept = rep(1, n), if (ncxreg > 0) xreg)
        ncxreg <- ncxreg + 1
    }
    if (method == "CSS-ML") {
        anyna <- anyNA(x)
        if (ncxreg) anyna <- anyna || anyNA(xreg)
        if (anyna) method <- "ML"
    }
    if (method == "CSS" || method == "CSS-ML") {
        ncond <- order[2] + seasonal$order[2] * seasonal$period
        ncond1 <- order[1] + seasonal$period * seasonal$order[1]
        ncond <- ncond + if (!missing(n.cond)) max(n.cond, ncond1) else ncond1
    } else ncond <- 0
    if (is.null(fixed)) fixed <- rep(NA_real_, narma + ncxreg)
    else if (length(fixed) != narma + ncxreg) stop("wrong length for 'fixed'")
    mask <- is.na(fixed)
    no.optim <- !any(mask)
    if (no.optim) transform.pars <- FALSE
    if (transform.pars) {
        ind <- arma[1L] + arma[2L] + seq_len(arma[3L])
        if (any(!mask[seq_len(arma[1L])]) || any(!mask[ind])) {
            warning("some AR parameters were fixed: setting transform.pars = FALSE")
            transform.pars <- FALSE
        }
    }
    init0 <- rep.int(0, narma)
    parscale <- rep(1, narma)
    if (ncxreg) {
        # the intercept/regressor initialization exactly as the differenced
        # regression arranges — the OLS of the differenced series
        dx <- x
        dxreg <- xreg
        if (order[2] > 0) {
            dx <- diff(dx, 1, order[2])
            dxreg <- diff(dxreg, 1, order[2])
        }
        if (seasonal$period > 1 && seasonal$order[2] > 0) {
            dx <- diff(dx, seasonal$period, seasonal$order[2])
            dxreg <- diff(dxreg, seasonal$period, seasonal$order[2])
        }
        # GNU's lm arrangement exactly — the LINPACK QR decomposition
        # path's rounding exactly as lm(dx ~ dxreg - 1, na.action = na.omit)
        # arranges the initial coefficients and their standard errors.
        ok <- !is.na(dx)
        if (anyNA(dxreg)) ok <- ok & apply(dxreg, 1L, function(r) !anyNA(r))
        dx_ok <- dx[ok]
        dxreg_ok <- dxreg[ok, , drop = FALSE]
        if (length(dx_ok) > ncol(dxreg_ok)) {
            fit <- .linpack_lsq(dxreg_ok, dx_ok)
            cf <- fit$coefficients
            rss <- sum(fit$residuals^2)
            rdf <- length(dx_ok) - fit$rank
            resvar <- rss / rdf
            ses <- numeric(ncol(dxreg_ok))
            for (j in seq_len(ncol(dxreg_ok))) {
                Rjj <- fit$qr[j, j]
                ses[j] <- sqrt(resvar * (1 / Rjj^2))
            }
        } else {
            cf <- numeric(ncol(dxreg))
            ses <- rep(1, ncol(dxreg))
        }
        init0 <- c(init0, as.numeric(cf))
        parscale <- c(parscale, 10 * ses)
    }
    if (is.null(init)) init <- init0
    if (!("parscale" %in% names(optim.control))) {
        optim.control$parscale <- parscale[mask]
    }
    coef <- as.double(fixed)
    if (method == "CSS") {
        armaCSS <- function(pp) {
            par <- as.double(fixed)
            par[mask] <- pp
            trarma <- .Call(C_ARIMA_transPars, par, arma, FALSE)
            xx <- x
            if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
            res <- .Call(C_ARIMA_CSS, xx, arma, trarma[[1L]], trarma[[2L]], ncond, FALSE)
            0.5 * log(res)
        }
        res <- if (no.optim) {
            list(convergence = 0, par = numeric(0), value = armaCSS(numeric(0)))
        } else {
            optim(init[mask], armaCSS, method = optim.method, control = optim.control)
        }
        coef[mask] <- res$par
        trarma <- .Call(C_ARIMA_transPars, coef, arma, FALSE)
        # GNU's prediction lattice exactly — the state-space model assembles
        # over the final coefficients exactly as the ML branch arranges.
        mod <- makeARIMA(trarma[[1L]], trarma[[2L]], Delta, kappa, SSinit)
        xx <- x
        if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% coef[narma + 1:ncxreg])
        .Call(C_ARIMA_Like, xx, mod, 0L, TRUE)
        val <- .Call(C_ARIMA_CSS, xx, arma, trarma[[1L]], trarma[[2L]], ncond, TRUE)
        sigma2 <- val[[1L]]
        var <- matrix(0, 0, 0)
        resid <- val[[2L]]
        value <- 2 * n.used * res$value + n.used + n.used * log(2 * pi)
        aic <- NA
    } else {
        # the ML path exactly as GNU arranges — the Kalman objective over
        # the transformed parameter lattice
        if (method == "CSS-ML") {
            armaCSSinit <- function(pp) {
                par <- as.double(fixed)
                par[mask] <- pp
                trarma <- .Call(C_ARIMA_transPars, par, arma, FALSE)
                xx <- x
                if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
                res <- .arima_css(xx, arma, trarma[[1]], trarma[[2]], ncond)
                0.5 * log(res[[1]])
            }
            res0 <- if (no.optim) {
                list(convergence = 0, par = numeric(0), value = armaCSSinit(numeric(0)))
            } else {
                optim(init[mask], armaCSSinit, method = optim.method)
            }
            if (res0$convergence == 0) init[mask] <- res0$par
            ncond <- 0
        }
        if (transform.pars) {
            init <- .Call(C_ARIMA_Invtrans, init, arma)
            ## enforce invertibility
            if (arma[2] > 0) {
                ind <- arma[1] + 1:arma[2]
                init[ind] <- .arima_ma_invert(init[ind])
            }
            if (arma[4] > 0) {
                ind <- sum(arma[1:3]) + 1:arma[4]
                init[ind] <- .arima_ma_invert(init[ind])
            }
        }
        trarma <- .Call(C_ARIMA_transPars, init, arma, transform.pars)
        mod <- makeARIMA(trarma[[1L]], trarma[[2L]], Delta, kappa, SSinit)
        armafn <- function(pp, trans) {
            par <- coef
            par[mask] <- pp
            trarma <- .Call(C_ARIMA_transPars, par, arma, trans)
            # upARIMA exactly — transition coefficients and stationary
            # covariance refresh through the selected SSinit covariance.
            phi <- trarma[[1L]]
            theta <- trarma[[2L]]
            p <- length(phi); q <- length(theta)
            mod$phi <- phi; mod$theta <- theta
            r <- max(p, q + 1L)
            if (p > 0) mod$T[1L:p, 1L] <- phi
            if (r > 1L) {
                mod$Pn[1L:r, 1L:r] <- if (SS.G) .Call(C_getQ0, phi, theta) else .Call(C_getQ0bis, phi, theta, 0)
            } else {
                mod$Pn[1L, 1L] <- if (p > 0) 1 / (1 - phi^2) else 1
            }
            mod$a[] <- 0
            xx <- x
            if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
            res <- .Call(C_ARIMA_Like, xx, mod, 0L, FALSE)
            s2 <- res[1L]/res[3L]
            0.5 * (log(s2) + res[2L]/res[3L])
        }
        res <- if (no.optim) {
            list(convergence = 0L, par = numeric(0L), value = armafn(numeric(0L), as.logical(transform.pars)))
        } else {
            optim(init[mask], armafn, method = optim.method, hessian = TRUE, control = optim.control, trans = as.logical(transform.pars))
        }
        coef[mask] <- res$par
        if (transform.pars) {
            ## enforce invertibility
            if (arma[2L] > 0L) {
                ind <- arma[1L] + 1L:arma[2L]
                if (all(mask[ind])) coef[ind] <- .arima_ma_invert(coef[ind])
            }
            if (arma[4L] > 0L) {
                ind <- sum(arma[1L:3L]) + 1L:arma[4L]
                if (all(mask[ind])) coef[ind] <- .arima_ma_invert(coef[ind])
            }
            if (any(coef[mask] != res$par)) {
                oldcode <- res$convergence
                res <- optim(coef[mask], armafn, method = optim.method,
                             hessian = TRUE,
                             control = list(maxit = 0L,
                                            parscale = optim.control$parscale),
                             trans = TRUE)
                res$convergence <- oldcode
                coef[mask] <- res$par
            }
            ## ensure the Hessian was computed inside the stationarity region
            A <- .Call(C_ARIMA_Gradtrans, as.double(coef), arma)
            A <- A[mask, mask]
            var <- crossprod(A, solve(res$hessian * n.used, A))
            coef <- .Call(C_ARIMA_undoPars, coef, arma)
        } else {
            var <- if (no.optim) numeric(0L) else solve(res$hessian * n.used)
        }
        trarma <- .Call(C_ARIMA_transPars, coef, arma, FALSE)
        mod <- makeARIMA(trarma[[1L]], trarma[[2L]], Delta, kappa, SSinit)
        xx <- x
        if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% coef[narma + 1:ncxreg])
        val <- .Call(C_ARIMA_Like, xx, mod, 0L, TRUE)
        sigma2 <- val[[1L]][1L] / n.used
        resid <- val[[2L]]
        value <- 2 * n.used * res$value + n.used + n.used * log(2 * pi)
        aic <- if (method != "CSS") value + 2 * sum(mask) + 2 else NA
    }
    nm <- NULL
    if (arma[1] > 0) nm <- c(nm, paste0("ar", 1:arma[1]))
    if (arma[2] > 0) nm <- c(nm, paste0("ma", 1:arma[2]))
    if (arma[3] > 0) nm <- c(nm, paste0("sar", 1:arma[3]))
    if (arma[4] > 0) nm <- c(nm, paste0("sma", 1:arma[4]))
    if (ncxreg > 0) nm <- c(nm, colnames(xreg))
    names(coef) <- nm
    tsp(resid) <- xtsp
    class(resid) <- "ts"
    structure(list(coef = coef, sigma2 = sigma2, var.coef = var, mask = mask,
                   loglik = -0.5 * value, aic = aic, arma = arma,
                   residuals = resid, call = match.call(), series = series,
                   code = res$convergence, n.cond = ncond, nobs = n.used,
                   model = mod),
              class = "Arima")
}




# GNU's partrans lattice in R exactly — the forward/inverse partial-
# autocorrelation transforms and the MA inversion.
.arima_invpartrans <- function(phi) {
    p <- length(phi)
    new <- phi
    work <- phi
    if (p > 1) {
        for (j in p:2) {
            a <- new[j]
            for (k in 1:(j - 1)) {
                work[k] <- (new[k] + a * new[j - k]) / (1 - a * a)
            }
            for (k in 1:(j - 1)) new[k] <- work[k]
        }
    }
    atanh(new)
}

.arima_ma_invert <- function(ma) {
    q <- length(ma)
    q0 <- max(which(c(1, ma) != 0)) - 1
    if (!q0) return(ma)
    roots <- polyroot(c(1, ma[1:q0]))
    ind <- Mod(roots) < 1
    if (all(!ind)) return(ma)
    if (q0 == 1) return(c(1 / ma[1], rep.int(0, q - q0)))
    roots[ind] <- 1 / roots[ind]
    x <- 1
    for (r in roots) x <- c(x, 0) - c(0, x) / r
    c(Re(x[-1L]), rep.int(0, q - q0))
}

# GNU's makeARIMA exactly — the state-space assembly with the Delta
# integration lattice and the diffuse covariance arrangement.
# GNU's predict.Arima arrangement exactly — the Kalman forecast lattice over
# the fitted state-space model, the prediction series reading the residual
# lattice's own time axis exactly as the ts lattice composes it.
predict.Arima <-
    function (object, n.ahead = 1L, newxreg = NULL, se.fit = TRUE, ...)
{
    myNCOL <- function(x) if (is.null(x)) 0 else NCOL(x)
    rsd <- object$residuals
    xr <- object$call$xreg
    xreg <- if (!is.null(xr)) eval.parent(xr) else NULL
    ncxreg <- myNCOL(xreg)
    if (myNCOL(newxreg) != ncxreg)
        stop("'xreg' and 'newxreg' have different numbers of columns")
    xtsp <- tsp(rsd)
    n <- length(rsd)
    arma <- object$arma
    coefs <- object$coef
    narma <- sum(arma[1L:4L])
    if (length(coefs) > narma) {
        if (names(coefs)[narma + 1L] == "intercept") {
            newxreg <- cbind(intercept = rep(1, n.ahead), newxreg)
            ncxreg <- ncxreg + 1L
        }
        xm <- if(narma == 0) drop(as.matrix(newxreg) %*% coefs)
        else drop(as.matrix(newxreg) %*% coefs[-(1L:narma)])
    }
    else xm <- 0
    if (arma[2L] > 0L) {
        ma <- coefs[arma[1L] + 1L:arma[2L]]
        if (any(Mod(polyroot(c(1, ma))) < 1))
            warning("MA part of model is not invertible")
    }
    if (arma[4L] > 0L) {
        ma <- coefs[sum(arma[1L:3L]) + 1L:arma[4L]]
        if (any(Mod(polyroot(c(1, ma))) < 1))
            warning("seasonal MA part of model is not invertible")
    }
    z <- KalmanForecast(n.ahead, object$model)
    pred <- ts(z[[1L]] + xm, start = xtsp[2L] + deltat(rsd),
               frequency = xtsp[3L])
    if (se.fit) {
        se <- ts(sqrt(z[[2L]] * object$sigma2),
                 start = xtsp[2L] + deltat(rsd),
                 frequency = xtsp[3L])
        list(pred=pred, se=se)
    }
    else pred
}



makeARIMA <- function(phi, theta, Delta, kappa = 1e6, SSinit = c("Gardner1980", "Rossignol2011"), tol = .Machine$double.eps) {
    if (anyNA(phi)) warning(gettextf("NAs in '%s'", "phi"), domain = NA)
    if (anyNA(theta)) warning(gettextf("NAs in '%s'", "theta"), domain = NA)
    p <- length(phi)
    q <- length(theta)
    r <- max(p, q + 1)
    d <- length(Delta)
    rd <- r + d
    Z <- c(1, rep.int(0, r - 1), Delta)
    T <- matrix(0, rd, rd)
    if (p > 0) T[1:p, 1] <- phi
    if (r > 1) {
        ind <- 2:r
        for (k in seq_along(ind)) T[ind[k] - 1, ind[k]] <- 1
    }
    if (d > 0) {
        T[r + 1, ] <- Z
        if (d > 1) {
            ind <- r + 2:d
            for (k in seq_along(ind)) T[ind[k], ind[k] - 1] <- 1
        }
    }
    if (q < r - 1) theta <- c(theta, rep.int(0, r - 1 - q))
    R <- c(1, theta, rep.int(0, d))
    V <- outer(R, R)
    h <- 0
    a <- rep(0, rd)
    Pn <- P <- matrix(0, rd, rd)
    if (r > 1) {
        Pn[1:r, 1:r] <- switch(match.arg(SSinit),
                               "Gardner1980" = .Call(C_getQ0, phi, theta),
                               "Rossignol2011" = .Call(C_getQ0bis, phi, theta, tol),
                               stop("invalid 'SSinit'"))
    } else {
        Pn[1, 1] <- if (p > 0) 1 / (1 - phi^2) else 1
    }
    if (d > 0) {
        for (i in 1:d) Pn[r + i, r + i] <- kappa
    }
    list(phi = phi, theta = theta, Delta = Delta, Z = Z, a = a, P = P, T = T, V = V,
         h = h, Pn = Pn)
}

logLik.Arima <- function(object, ...) {
    res <- if (is.na(object$aic)) NA else object$loglik
    class(res) <- "logLik"
    attr(res, "df") <- sum(object$mask) + 1
    attr(res, "nobs") <- object$nobs
    res
}

nobs.Arima <- function(object, ...) object$nobs



