## GNU's defunct lattice exactly — arima0.diag errors with the defunct
## message exactly as the arrangement arranges.
## GNU's arima0 lattice verbatim from src/library/stats/R/arma0.R, the
## stateful .Call lattice folded into the `.arima0_eval` value primitive —
## every objective evaluation constructing the Starma state locally, the
## parameter transforms riding pure R transliterations of pacf.c exactly.

## pacf.c's partrans exactly — tanh onto the PACF lattice then the
## Durbin-Levinson recursion recovering autoregression coefficients.
.arima0_partrans <- function(raw) {
    p <- length(raw)
    if (p > 100) stop("can only transform 100 pars in arima0")
    if (p == 0) return(raw)
    work <- numeric(p)
    new <- numeric(p)
    for (j in 1:p) {
        mapped <- tanh(raw[j])
        work[j] <- mapped
        new[j] <- mapped
    }
    if (p > 1) {
        for (j in 2:p) {
            a <- new[j]
            for (k in 1:(j - 1)) {
                work[k] <- work[k] - a * new[j - k]
            }
            new[1:(j - 1)] <- work[1:(j - 1)]
        }
    }
    new
}

## pacf.c's invpartrans exactly — the recursion reversed then atanh.
.arima0_invpartrans <- function(phi) {
    p <- length(phi)
    if (p > 100) stop("can only transform 100 pars in arima0")
    if (p == 0) return(phi)
    work <- numeric(p)
    new <- numeric(p)
    for (j in 1:p) {
        work[j] <- phi[j]
        new[j] <- phi[j]
    }
    if (p > 1) {
        for (j in (p - 1):1) {
            a <- new[j + 1]
            denom <- 1 - a * a
            for (k in 1:j) {
                work[k] <- (new[k] + a * new[j + 1 - k]) / denom
            }
            new[1:j] <- work[1:j]
        }
    }
    for (j in 1:p) new[j] <- atanh(new[j])
    new
}

## pacf.c's dotrans exactly — each ARMA group transforming independently,
## regression coefficients passing through untouched.
.arima0_dotrans <- function(mp, mq, msp, msq, m, raw, trans) {
    n <- mp + mq + msp + msq + m
    new <- raw[1:n]
    if (!trans) return(new)
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        end <- start + order - 1
        if (order > 0) new[start:end] <- .arima0_partrans(raw[start:end])
        start <- end + 1
    }
    new
}

## pacf.c's Invtrans exactly — the inverse applied per group.
.arima0_invtrans <- function(mp, mq, msp, msq, m, raw) {
    n <- mp + mq + msp + msq
    new <- raw
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        end <- start + order - 1
        if (order > 0) new[start:end] <- .arima0_invpartrans(raw[start:end])
        start <- end + 1
    }
    if (m > 0 && n + m <= length(raw)) new[(n + 1):(n + m)] <- raw[(n + 1):(n + m)]
    new
}

## pacf.c's Gradtrans exactly — the one-sided numerical Jacobian of the
## transform with eps = 1e-3, identity outside the ARMA groups.
.arima0_gradtrans <- function(mp, mq, msp, msq, m, raw) {
    eps <- 1e-3
    n <- mp + mq + msp + msq + m
    A <- diag(n)
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        if (order > 0) {
            end <- start + order - 1
            base <- raw[start:end]
            w2 <- .arima0_partrans(base)
            for (i in 1:order) {
                w1 <- base
                w1[i] <- w1[i] + eps
                w3 <- .arima0_partrans(w1)
                for (j in 1:order) {
                    A[start + i - 1, start + j - 1] <- (w3[j] - w2[j]) / eps
                }
            }
        }
        start <- start + order
    }
    A
}

arima0 <- function(x, order = c(0L, 0L, 0L),
                   seasonal = list(order = c(0L, 0L, 0L), period = NA),
                   xreg = NULL, include.mean = TRUE, delta = 0.01,
                   transform.pars = TRUE, fixed = NULL, init = NULL,
                   method = c("ML", "CSS"), n.cond,
                   optim.control = list())
{
    arCheck <- function(ar)
    {
        p <- max(which(c(1, -ar) != 0)) - 1
        if(!p) return(TRUE)
        all(Mod(polyroot(c(1, -ar[1L:p]))) > 1)
    }

    maInvert <- function(ma)
    {
        ## polyroot can't cope with leading zero.
        q <- length(ma)
        q0 <- max(which(c(1,ma) != 0)) - 1L
        if(!q0) return(ma)
        roots <- polyroot(c(1, ma[1L:q0]))
        ind <- Mod(roots) < 1
        if(all(!ind)) return(ma)
        warning("converting non-invertible initial MA values")
        if(q0 == 1) return(c(1/ma[1L], rep(0, q-q0)))
        roots[ind] <- 1/roots[ind]
        x <- 1
        for(r in roots) x <- c(x, 0) - c(0, x)/r
        c(Re(x[-1L]), rep(0, q-q0))
    }

    series <- deparse1(substitute(x))
    if(NCOL(x) > 1L)
        stop("only implemented for univariate time series")
    method <- match.arg(method)

    x <- as.ts(x)
    if(!is.numeric(x))
        stop("'x' must be numeric")
    dim(x) <- NULL
    n <- length(x)

    if(!missing(order))
        if(!is.numeric(order) || length(order) != 3L || any(order < 0))
            stop("'order' must be a non-negative numeric vector of length 3")
    if(!missing(seasonal))
        if(is.list(seasonal)) {
            if(is.null(seasonal$order))
                stop("'seasonal' must be a list with component 'order'")
            if(!is.numeric(seasonal$order) || length(seasonal$order) != 3L
               || any(seasonal$order < 0L))
                stop("'seasonal$order' must be a non-negative numeric vector of length 3")
        } else if(is.numeric(seasonal)) {
            if(length(seasonal) != 3L || any(seasonal < 0))
                stop("if not a list, 'seasonal' must be a non-negative numeric vector of length 3")
            seasonal <- list(order=seasonal)
        } else stop("'seasonal' is neither a list with component 'order' nor a numeric vector of length 3")

    if(is.null(seasonal$period) || is.na(seasonal$period)
       || seasonal$period == 0) seasonal$period <- frequency(x)
    arma <- c(order[-2L], seasonal$order[-2L], seasonal$period,
              order[2L], seasonal$order[2L])
    narma <- sum(arma[1L:4L])
    if(d <- order[2L]) x <- diff(x, 1, d)
    if(d <- seasonal$order[2L]) x <- diff(x, seasonal$period, d)
    xtsp <- tsp(x)
    tsp(x) <- NULL
    nd <- order[2L] + seasonal$order[2L]
    n.used <- length(x)
    ncond <- n - n.used
    if(method == "CSS") {
        ncond1 <- order[1L] + seasonal$period * seasonal$order[1L]
        ncond <- if(!missing(n.cond)) ncond + max(n.cond, ncond1)
        else ncond + ncond1
    }
    if(is.null(xreg)) {
        ncxreg <- 0
    } else {
        if(NROW(xreg) != n) stop("lengths of 'x' and 'xreg' do not match")
        ncxreg <- NCOL(xreg)
    }
    class(xreg) <- NULL
    if(include.mean && (nd == 0)) {
        if(is.matrix(xreg) && is.null(colnames(xreg)))
            colnames(xreg) <- paste0("xreg", 1L:ncxreg)
        xreg <- cbind(intercept = rep_len(1, n), xreg = xreg)
        ncxreg <- ncxreg + 1
    }

    if (is.null(fixed)) fixed <- rep_len(NA_real_, narma + ncxreg)
    else if(length(fixed) != narma + ncxreg) stop("wrong length for 'fixed'")
    mask <- is.na(fixed)
    if(!any(mask)) stop("all parameters were fixed")
    if(transform.pars && any(!mask[1L:narma])) {
        warning("some ARMA parameters were fixed: setting transform.pars = FALSE")
        transform.pars <- FALSE
    }

    if(ncxreg) {
        if(d <- order[2L]) xreg <- diff(xreg, 1, d)
        if(d <- seasonal$order[2L]) xreg <- diff(xreg, seasonal$period, d)
        xreg <- as.matrix(xreg)
        if(qr(na.omit(xreg))$rank < ncol(xreg)) stop("'xreg' is collinear")
        if(is.null(cn <- colnames(xreg)))
            cn <- paste0("xreg", 1L:ncxreg)
    }
    if(anyNA(x) || (ncxreg && anyNA(xreg)))
        if(method == "ML" && delta >= 0) {
            warning("NAs present: setting 'delta' to -1")
            delta <- -1
        }

    init0 <- rep_len(0, narma)
    parscale <- rep_len(1, narma)
    if (ncxreg) {
        orig.xreg <- (ncxreg == 1) || any(!mask[narma + 1L:ncxreg])
        if(!orig.xreg) {
            S <- svd(na.omit(xreg))
            xreg <- xreg %*% S$v
        }
        ## lm.fit's QR least squares exactly — complete cases first, the
        ## coefficients through the triangular factor and the standard
        ## errors from the diagonal of the triangular inverse exactly as
        ## summary.lm's chol2inv lattice arranges.
        cc <- complete.cases(x, xreg)
        xx <- as.double(x[cc])
        xr <- xreg[cc, , drop = FALSE]
        zfit <- qr(xr)
        xcoef <- qr.coef(zfit, xx)
        xresid <- xx - qr.fitted(zfit, xx)
        xdf <- length(xx) - zfit$rank
        xsigma <- sqrt(sum(xresid^2) / xdf)
        Rfac <- qr.R(zfit)
        Rinv <- backsolve(Rfac, diag(ncol(Rfac)))
        ses <- xsigma * sqrt(diag(Rinv %*% t(Rinv)))
        init0 <- c(init0, xcoef)
        parscale <- c(parscale, ses)
    }

    storage.mode(x) <- storage.mode(xreg) <- "double"
    if(method == "CSS") transform.pars <- 0
    ncond2 <- ncond - (n - n.used)
    is.css <- method == "CSS"
    trans.flag <- transform.pars > 0

    ## the stateful .Call lattice folded into the value primitive — one
    ## evaluation constructing the Starma state locally exactly as
    ## pacf.c's arma0fa arranges.
    arma0f <- function(p)
    {
        par <- as.double(fixed)
        par[mask] <- p
        .arima0_eval(arma, x, xreg, par, delta, trans.flag, is.css, ncond2)$value
    }

    if(!is.null(init)) {
        if(length(init) != length(init0))
            stop("'init' is of the wrong length")
        if(any(ind <- is.na(init))) init[ind] <- init0[ind]
        if(transform.pars) {
            if(any(!mask[1L:narma]))
                warning("transformed ARMA parameters were fixed")
            if(arma[1L] > 0)
                if(!arCheck(init[1L:arma[1L]]))
                    stop("non-stationary AR part")
            if(arma[3L] > 0)
                if(!arCheck(init[sum(arma[1L:2L]) + 1L:arma[3L]]))
                    stop("non-stationary seasonal AR part")
            if(arma[2L] > 0) {
                ind <- arma[1L] + 1L:arma[2L]
                init[ind] <- maInvert(init[ind])
            }
            if(arma[4L] > 0) {
                ind <- sum(arma[1L:3L]) + 1L:arma[4L]
                init[ind] <- maInvert(init[ind])
            }
            init <- .arima0_invtrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(init))
        }
    } else init <- init0

    if(!("parscale" %in% names(optim.control)))
       optim.control$parscale <- parscale[mask]
    res <- optim(init[mask], arma0f, method = "BFGS",
                 hessian = TRUE, control = optim.control)
    if((code <- res$convergence) > 0)
        warning(gettextf("possible convergence problem: optim gave code = %d",
                         code), domain = NA)
    coef <- res$par

    if(transform.pars) {
        cf <- fixed
        cf[mask] <- coef
        ## the Jacobian computed inside the stationarity region exactly
        ## as pacf.c's Gradtrans arranges
        A <- .arima0_gradtrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(cf))[mask, mask]
        var <- t(A) %*% solve(res$hessian*length(x)) %*% A
        coef <- .arima0_dotrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(cf), TRUE)[mask]
    } else var <- solve(res$hessian*length(x))
    ## the final evaluation exactly — transformed coefficients in the
    ## untransformed lattice, sigma2 and residuals from the same pass.
    par.final <- as.double(fixed)
    par.final[mask] <- coef
    final <- .arima0_eval(arma, x, xreg, par.final, delta, FALSE, is.css, ncond2)
    sigma2 <- final$sigma2
    resid <- final$resid
    tsp(resid) <- xtsp
    class(resid) <- "ts"
    n.used <- sum(!is.na(resid))
    nm <- NULL
    if(arma[1L] > 0L) nm <- c(nm, paste0("ar", 1L:arma[1L]))
    if(arma[2L] > 0L) nm <- c(nm, paste0("ma", 1L:arma[2L]))
    if(arma[3L] > 0L) nm <- c(nm, paste0("sar", 1L:arma[3L]))
    if(arma[4L] > 0L) nm <- c(nm, paste0("sma", 1L:arma[4L]))
    fixed[mask] <- coef
    if(ncxreg > 0L) {
        nm <- c(nm, cn)
        if(!orig.xreg) {
            ind <- narma + 1L:ncxreg
            fixed[ind] <- S$v %*% fixed[ind]
            A <- diag(narma + ncxreg)
            A[ind, ind] <- S$v
            A <- A[mask, mask]
            var <- A %*% var %*% t(A)
        }
    }
    names(fixed) <- nm
    names(arma) <- c("ar", "ma", "sar", "sma", "period", "diff", "sdiff")
    dimnames(var) <- list(nm[mask], nm[mask])
    value <- 2 * n.used * res$value + n.used + n.used*log(2*pi)
    aic <- if(method != "CSS") value + 2*length(coef) + 2 else NA
    res <- list(coef = fixed, sigma2 = sigma2, var.coef = var, mask = mask,
                loglik = -0.5*value, aic = aic, arma = arma,
                residuals = resid,
                call = match.call(), series = series,
                code = code, n.cond = ncond)
    class(res) <- "arima0"
    res
}

print.arima0 <- function(x, digits = max(3L, getOption("digits") - 3L),
                         se = TRUE, ...)
{
    cat("\nCall:", deparse(x$call, width.cutoff = 75L), "", sep = "\n")
    cat("Coefficients:\n")
    coef <- round(x$coef, digits = digits)
    if (se && nrow(x$var.coef)) {
        ses <- rep_len(0, length(coef))
        ses[x$mask] <- round(sqrt(diag(x$var.coef)), digits = digits)
        coef <- matrix(coef, 1, dimnames = list(NULL, names(coef)))
        coef <- rbind(coef, s.e. = ses)
    }
    print.default(coef, print.gap = 2)
    cm <- x$call$method
    if(is.null(cm) || cm != "CSS")
        cat("\nsigma^2 estimated as ", format(x$sigma2, digits = digits),
            ":  log likelihood = ", format(round(x$loglik, 2L)),
            ",  aic = ", format(round(x$aic, 2L)), "\n", sep = "")
    else
        cat("\nsigma^2 estimated as ",
            format(x$sigma2, digits = digits),
            ":  part log likelihood = ", format(round(x$loglik,2)),
            "\n", sep = "")
    invisible(x)
}

predict.arima0 <- function(object, n.ahead = 1L, newxreg = NULL, se.fit = TRUE, ...) {
    myNCOL <- function(x) if (is.null(x)) 0L else NCOL(x)
    data <- eval.parent(str2lang(object$series))
    xr <- object$call$xreg
    xreg <- if (!is.null(xr)) eval.parent(xr) else NULL
    ncxreg <- myNCOL(xreg)
    if (myNCOL(newxreg) != ncxreg)
        stop("'xreg' and 'newxreg' have different numbers of columns")
    class(xreg) <- NULL
    xtsp <- tsp(object$residuals)
    n <- length(data)
    arma <- as.integer(object$arma)
    coefs <- object$coef
    narma <- sum(arma[1L:4L])
    if (length(coefs) > narma) {
        if (names(coefs)[narma + 1L] == "intercept") {
            xreg <- cbind(intercept = rep_len(1, n), xreg)
            newxreg <- cbind(intercept = rep_len(1, n.ahead), newxreg)
            ncxreg <- ncxreg + 1L
        }
        data <- data - as.matrix(xreg) %*% coefs[-(1L:narma)]
        xm <- drop(as.matrix(newxreg) %*% coefs[-(1L:narma)])
    } else xm <- 0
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
    Delta <- 1
    if (arma[6L] > 0L) for (i in seq_len(arma[6L])) Delta <- c(Delta, 0) - c(0, Delta)
    if (arma[7L] > 0L) for (i in seq_len(arma[7L])) {
        s <- arma[5L]
        Delta <- c(Delta, rep(0, s)) - c(rep(0, s), Delta)
    }
    Delta <- -Delta[-1L]
    trarma <- .Call(C_ARIMA_transPars, as.double(coefs), arma, FALSE)
    mod <- makeARIMA(trarma[[1L]], trarma[[2L]], Delta)
    kr <- KalmanRun(as.double(data), mod, update = TRUE)
    z <- KalmanForecast(as.integer(n.ahead), attr(kr, "mod"))
    pred <- ts(z[[1L]] + xm, start = xtsp[2L] + deltat(data), frequency = xtsp[3L])
    if (se.fit) {
        se <- ts(sqrt(z[[2L]] * object$sigma2), start = xtsp[2L] + deltat(data),
                 frequency = xtsp[3L])
        list(pred = pred, se = se)
    } else pred
}

arima0.diag <- function(...) {
    stop("'arima0.diag' is defunct.\nSee help(\"Defunct\")", call. = FALSE)
}

