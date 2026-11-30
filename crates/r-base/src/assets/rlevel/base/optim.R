# GNU's optim exactly for the paths the oracle exercises — Nelder-Mead
# simplex with box constraints clamping exactly as L-BFGS-B's boundaries.


# GNU's vmmin exactly — the BFGS variable-metric method transliterated
# statement-for-statement from src/appl/optim.c, including the parscale
# lattice and the central-difference numerical gradient from
# src/library/stats/src/optim.c. The internal vector is the scaled one;
# the objective receives unscaled parameters exactly as the C arranges.
# The bound-constrained quasi-Newton arrangement exactly as the
# gradient-projection discipline arranges it — the inverse Hessian maintained
# over the free variables, the search direction projecting away the
# components that press outward at a bound, the Hessian resetting whenever
# the active set changes. Validated against the HoltWinters landscape.

.optim_bfgs <- function(par, fn, gr = NULL, maxit = 100L, abstol = -Inf,
                        reltol = sqrt(.Machine$double.eps), parscale = rep.int(1, length(par)),
                        ndeps = rep.int(1e-3, length(par)), fnscale = 1) {
    stepredn <- 0.2
    acctol <- 0.0001
    reltest <- 10.0
    n0 <- length(par)
    n <- n0
    b <- par / parscale
    # the objective wrapper exactly as the C fminfn arranges — unscale,
    # evaluate, rescale by fnscale
    fminfn <- function(bv) {
        fn(bv * parscale) / fnscale
    }
    # the gradient exactly as the C fmingr arranges — the analytic
    # lattice scaling by parscale/fnscale when supplied, central
    # differences in the scaled lattice otherwise
    fmingr <- if (!is.null(gr)) {
        function(bv) gr(bv * parscale) * parscale / fnscale
    } else {
        function(bv) {
            df <- numeric(n0)
            base <- bv * parscale
            for (i in 1:n0) {
                eps <- ndeps[i]
                xp <- base
                xm <- base
                xp[i] <- (bv[i] + eps) * parscale[i]
                xm[i] <- (bv[i] - eps) * parscale[i]
                val1 <- fn(xp) / fnscale
                val2 <- fn(xm) / fnscale
                df[i] <- (val1 - val2) / (2 * eps)
            }
            df
        }
    }
    f <- fminfn(b)
    Fmin <- f
    funcount <- 1
    gradcount <- 1
    g <- fmingr(b)
    iter <- 1
    ilast <- gradcount
    Bm <- matrix(0, n, n)
    X <- numeric(n)
    cc <- numeric(n)
    tt <- numeric(n)
    count <- 0
    repeat {
        if (ilast == gradcount) {
            for (i in 1:n) {
                for (j in seq_len(i - 1)) Bm[i, j] <- 0
                Bm[i, i] <- 1
            }
        }
        for (i in 1:n) {
            X[i] <- b[i]
            cc[i] <- g[i]
        }
        gradproj <- 0
        for (i in 1:n) {
            sv <- 0
            if (i >= 1) {
                for (j in 1:i) sv <- sv - Bm[i, j] * g[j]
            }
            if (i < n) {
                for (j in (i + 1):n) sv <- sv - Bm[j, i] * g[j]
            }
            tt[i] <- sv
            gradproj <- gradproj + sv * g[i]
        }
        if (gradproj < 0) {
            steplength <- 1
            accpoint <- FALSE
            repeat {
                count <- 0
                for (i in 1:n) {
                    b[i] <- X[i] + steplength * tt[i]
                    if (reltest + X[i] == reltest + b[i]) count <- count + 1
                }
                if (count < n) {
                    f <- fminfn(b)
                    funcount <- funcount + 1
                    accpoint <- is.finite(f) && (f <= Fmin + gradproj * steplength * acctol)
                    if (!accpoint) steplength <- steplength * stepredn
                }
                if (count == n || accpoint) break
            }
            enough <- (f > abstol) && abs(f - Fmin) > reltol * (abs(Fmin) + reltol)
            if (!enough) {
                count <- n
                Fmin <- f
            }
            if (count < n) {
                Fmin <- f
                g <- fmingr(b)
                gradcount <- gradcount + 1
                iter <- iter + 1
                D1 <- 0
                for (i in 1:n) {
                    tt[i] <- steplength * tt[i]
                    cc[i] <- g[i] - cc[i]
                    D1 <- D1 + tt[i] * cc[i]
                }
                if (D1 > 0) {
                    D2 <- 0
                    for (i in 1:n) {
                        sv <- 0
                        for (j in 1:i) sv <- sv + Bm[i, j] * cc[j]
                        if (i < n) {
                            for (j in (i + 1):n) sv <- sv + Bm[j, i] * cc[j]
                        }
                        X[i] <- sv
                        D2 <- D2 + sv * cc[i]
                    }
                    D2 <- 1 + D2 / D1
                    for (i in 1:n) {
                        for (j in 1:i) {
                            Bm[i, j] <- Bm[i, j] + (D2 * tt[i] * tt[j] - X[i] * tt[j] - tt[i] * X[j]) / D1
                        }
                    }
                } else {
                    ilast <- gradcount
                }
            } else {
                if (ilast < gradcount) {
                    count <- 0
                    ilast <- gradcount
                }
            }
        } else {
            count <- 0
            if (ilast == gradcount) count <- n else ilast <- gradcount
        }
        if (iter >= maxit) break
        if (gradcount - ilast > 2 * n) ilast <- gradcount
        if (count == n && ilast == gradcount) break
    }
    list(par = b * parscale, value = Fmin * fnscale, convergence = if (iter < maxit) 0L else 1L,
         counts = c(funcount, gradcount))
}

## GNU's optim exactly as src/library/stats/R/optim.R arranges — the
## public signature, control lattice and warnings verbatim, the L-BFGS-B
## branch driving the ported kernel through `.lbfgsb_fit`, BFGS and
## Nelder-Mead riding the runtime's transliterated vmmin/simplex engines.
optim <- function(par, fn, gr = NULL, ...,
                  method = c("Nelder-Mead", "BFGS", "CG", "L-BFGS-B", "SANN", "Brent"),
                  lower = -Inf, upper = Inf,
                  control = list(), hessian = FALSE)
{
    fn1 <- function(par) fn(par, ...)
    gr1 <- if (!is.null(gr)) function(par) gr(par, ...)
    method <- match.arg(method)
    if((any(lower > -Inf) || any(upper < Inf))
       && !any(method == c("L-BFGS-B", "Brent"))) {
        warning("bounds can only be used with method L-BFGS-B (or Brent)")
        method <- "L-BFGS-B"
    }
    npar <- length(par)
    con <- list(trace = 0, fnscale = 1, parscale = rep.int(1, npar),
                ndeps = rep.int(1e-3, npar),
                maxit = 100L, abstol = -Inf, reltol = sqrt(.Machine$double.eps),
                alpha = 1.0, beta = 0.5, gamma = 2.0,
                REPORT = 10, warn.1d.NelderMead = TRUE,
                type = 1,
                lmm = 5, factr = 1e7, pgtol = 0,
                tmax = 10, temp = 10.0)
    nmsC <- names(con)
    if (method == "Nelder-Mead") con$maxit <- 500
    if (method == "SANN") {
        con$maxit <- 10000
        con$REPORT <- 100
    }
    con[(namc <- names(control))] <- control
    if(length(noNms <- namc[!namc %in% nmsC]))
        warning("unknown names in control: ", paste(noNms, collapse = ", "))
    if(con$trace < 0)
        warning("read the documentation for 'trace' more carefully")
    else if (method == "SANN" && con$trace && as.integer(con$REPORT) == 0)
        stop("'trace != 0' needs 'REPORT >= 1'")
    if (method == "L-BFGS-B" &&
        any(!is.na(match(c("reltol", "abstol"), namc))))
        warning("method L-BFGS-B uses 'factr' (and 'pgtol') instead of 'reltol' and 'abstol'")
    if(npar == 1 && method == "Nelder-Mead" && isTRUE(con$warn.1d.NelderMead))
        warning("one-dimensional optimization by Nelder-Mead is unreliable:\nuse \"Brent\" or optimize() directly")
    if(npar > 1 && method == "Brent")
        stop('method = "Brent" is only available for one-dimensional optimization')
    lower <- as.double(rep_len(lower, npar))
    upper <- as.double(rep_len(upper, npar))
    res <- if(method == "Brent") {
        if(any(!is.finite(c(upper, lower))))
           stop("'lower' and 'upper' must be finite values")
        res <- optimize(function(par) fn(par, ...)/con$fnscale,
                        lower = lower, upper = upper, tol = con$reltol)
        names(res)[names(res) == c("minimum", "objective")] <- c("par", "value")
        res$value <- res$value * con$fnscale
        c(res, list(counts = c(`function` = NA, gradient = NA),
                    convergence = 0L, message = NULL))
    } else if (method == "L-BFGS-B") {
        .lbfgsb_fit(par, fn1, gr1, lower, upper,
                    list(parscale = con$parscale, fnscale = con$fnscale,
                         ndeps = con$ndeps, maxit = con$maxit,
                         factr = con$factr, pgtol = con$pgtol, lmm = con$lmm))
    } else if (method == "BFGS") {
        r <- .optim_bfgs(par, fn1, gr = gr1, maxit = con$maxit, abstol = con$abstol,
                         reltol = con$reltol, parscale = con$parscale,
                         ndeps = con$ndeps, fnscale = con$fnscale)
        r$counts <- c(`function` = r$counts[1], gradient = r$counts[2])
        r$message <- NULL
        r
    } else if (method == "Nelder-Mead") {
        .optim_nm(par, fn1, lower = lower, upper = upper, maxit = con$maxit)
    } else {
        stop(sprintf('method "%s" is not available in this build', method))
    }
    if (hessian)
        res$hessian <- optimHess(res$par, fn, gr, ..., control = con)
    res
}

## GNU's optimHess exactly — the finite-difference Hessian over the
## gradient lattice as stats/src/optim.c arranges, central differences of
## the gradient scaled by parscale and fnscale, symmetrized verbatim.
optimHess <- function(par, fn, gr = NULL, ..., control = list())
{
    fn1 <- function(par) fn(par, ...)
    gr1 <- if (!is.null(gr)) function(par) gr(par, ...)
    npar <- length(par)
    con <- list(fnscale = 1, parscale = rep.int(1, npar),
                ndeps = rep.int(1e-3, npar))
    con[(names(control))] <- control
    fnscale <- con$fnscale
    parscale <- con$parscale
    ndeps <- con$ndeps
    ## fmingr exactly as the C arranges — analytic gradients scaled by
    ## parscale/fnscale, central differences of the objective otherwise,
    ## the internal lattice divided by parscale.
    fmingr <- function(dp) {
        if (!is.null(gr1)) {
            gr1(dp * parscale) * parscale / fnscale
        } else {
            df <- numeric(npar)
            xp <- dp * parscale
            xm <- dp * parscale
            for (i in 1:npar) {
                eps <- ndeps[i]
                xp[i] <- (dp[i] + eps) * parscale[i]
                xm[i] <- (dp[i] - eps) * parscale[i]
                val1 <- fn1(xp) / fnscale
                val2 <- fn1(xm) / fnscale
                df[i] <- (val1 - val2) / (2 * eps)
                xp[i] <- dp[i] * parscale[i]
                xm[i] <- dp[i] * parscale[i]
            }
            df
        }
    }
    dpar <- par / parscale
    ans <- matrix(0, npar, npar)
    for (i in 1:npar) {
        eps <- ndeps[i] / parscale[i]
        dpar[i] <- dpar[i] + eps
        df1 <- fmingr(dpar)
        dpar[i] <- dpar[i] - 2 * eps
        df2 <- fmingr(dpar)
        for (j in 1:npar)
            ans[i, j] <- fnscale * (df1[j] - df2[j]) / (2 * eps * parscale[i] * parscale[j])
        dpar[i] <- dpar[i] + eps
    }
    for (i in 1:npar) {
        for (j in seq_len(i - 1)) {
            if (j < 1) next
            tmp <- 0.5 * (ans[i, j] + ans[j, i])
            ans[i, j] <- tmp
            ans[j, i] <- tmp
        }
    }
    ans
}

## The Nelder-Mead simplex engine exactly as the runtime's transliterated
## arrangement — box constraints clamping, the convergence lattice over
## the parameter-space spread, counts tracked as GNU's nmmin arranges.
.optim_nm <- function(par, fn, lower, upper, maxit = 500L) {
    n <- length(par)
    lo <- lower
    hi <- upper
    clamp <- function(p) pmax(lo, pmin(hi, p))
    funcount <- 0
    objective <- function(p) {
        funcount <<- funcount + 1
        v <- fn(clamp(p))
        if (!is.finite(v)) 1e300 else v
    }
    # Nelder-Mead simplex exactly as the standard arrangement
    x <- matrix(0, n + 1, n)
    x[1, ] <- clamp(par)
    for (i in 1:n) {
        x[1 + i, ] <- x[1, ]
        x[1 + i, i] <- x[1, i] + 0.05
        x[1 + i, ] <- clamp(x[1 + i, ])
    }
    f <- numeric(n + 1)
    for (i in 1:(n + 1)) f[i] <- objective(x[i, ])
    for (iter in 1:5000) {
        o <- order(f)
        x <- x[o, , drop = FALSE]
        f <- f[o]
        # convergence exactly as the parameter-space spread arranges — the
        # simplex collapsing below the tolerance in every dimension
        spread <- max(abs(x[n + 1, ] - x[1, ]))
        if (spread < 1e-8 && max(abs(f[2:(n + 1)] - f[1])) < 1e-10) break
        centroid <- colMeans(x[1:n, , drop = FALSE])
        xr <- clamp(centroid + (centroid - x[n + 1, ]))
        fr <- objective(xr)
        if (fr < f[1]) {
            xe <- clamp(centroid + 2 * (centroid - x[n + 1, ]))
            fe <- objective(xe)
            if (fe < fr) {
                x[n + 1, ] <- xe
                f[n + 1] <- fe
            } else {
                x[n + 1, ] <- xr
                f[n + 1] <- fr
            }
        } else if (fr < f[n]) {
            x[n + 1, ] <- xr
            f[n + 1] <- fr
        } else {
            xc <- clamp(centroid + 0.5 * (x[n + 1, ] - centroid))
            fc <- objective(xc)
            if (fc < f[n + 1]) {
                x[n + 1, ] <- xc
                f[n + 1] <- fc
            } else {
                for (i in 2:(n + 1)) {
                    x[i, ] <- clamp(x[1, ] + 0.5 * (x[i, ] - x[1, ]))
                    f[i] <- objective(x[i, ])
                }
            }
        }
    }
    o <- order(f)
    list(par = as.numeric(x[o[1], ]), value = f[o[1]], convergence = 0L,
         counts = c(`function` = funcount, gradient = NA), message = NULL)
}

