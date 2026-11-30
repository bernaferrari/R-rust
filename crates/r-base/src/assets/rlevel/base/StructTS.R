# GNU's StructTS exactly — the structural time series fit over the Kalman
# lattice with the variance-scaled parameter arrangement.
StructTS <- function(x, type = c("level", "trend", "BSM"), init = NULL, fixed = NULL,
                     optim.control = NULL) {
    type <- match.arg(type)
    if (type == "BSM" && frequency(x) < 2)
        stop("frequency must be a positive integer >= 2 for BSM")
    makeLevel <- function(x) {
        T <- matrix(1, 1L, 1L)
        Z <- 1
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- xm
        P <- Pn <- matrix(0, 1L, 1L)
        h <- 1.0
        V <- diag(1L)
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    makeTrend <- function(x) {
        T <- matrix(c(1, 0, 1, 1), 2L, 2L)
        Z <- c(1, 0)
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- c(xm, 0)
        P <- Pn <- matrix(0, 2L, 2L)
        h <- 1.0
        V <- diag(2L)
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    makeBSM <- function(x, nf) {
        T <- matrix(0, nf + 1L, nf + 1L)
        T[1L:2L, 1L:2L] <- c(1, 0, 1, 1)
        T[3L, ] <- c(0, 0, rep(-1, nf - 1L))
        if (nf >= 3L) {
            ind <- 3:nf
            T[cbind(ind + 1L, ind)] <- 1
        }
        Z <- c(1, 0, 1, rep(0, nf - 2L))
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- c(xm, rep(0, nf))
        P <- Pn <- matrix(0, nf + 1L, nf + 1L)
        h <- 1.0
        V <- diag(c(1, 1, 1, rep(0, nf - 2L)))
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    x <- as.ts(x)
    if (is.na(x[1L])) stop("the first value of the time series must not be missing")
    type <- if (missing(type)) {
        if (frequency(x) > 1) "BSM" else "trend"
    } else {
        match.arg(type, c("level", "trend", "BSM"))
    }
    dim(x) <- NULL
    xtsp <- attr(x, "tsp")
    nf <- frequency(x)
    Z <- switch(type,
                level = makeLevel(x),
                trend = makeTrend(x),
                BSM = makeBSM(x, nf))
    vx <- var(x, na.rm = TRUE) / 100
    np0 <- switch(type, level = 1L, trend = 2L, BSM = 3L)
    np <- np0
    Z$P[] <- 1e6 * vx
    if (is.null(fixed)) fixed <- rep(NA_real_, np + 1L)
    mask <- is.na(fixed)
    cf <- fixed / vx
    init <- if (is.null(init)) rep(1, np + 1L) else init / vx
    y <- x
    getLike <- function(par) {
        pp <- cf
        pp[mask] <- par
        if (all(pp == 0)) return(1000)
        for (i in 1:np) Z$V[i, i] <- pp[i] * vx
        Z$h <- pp[np + 1L] * vx
        zz <- .kalman_like(y, Z$Z, Z$a, as.numeric(Z$P), Z$T, Z$V,
                           Z$h, as.numeric(Z$Pn), -1)
        0.5 * sum(zz[[1]])
    }
    res <- optim(init[mask], getLike, method = "L-BFGS-B",
                 lower = rep(0, np + 1L), upper = rep(Inf, np + 1L),
                 control = if (is.null(optim.control)) list() else optim.control)
    coef <- cf
    coef[mask] <- res$par
    for (i in 1:np) Z$V[i, i] <- coef[i] * vx
    Z$h <- coef[np + 1L] * vx
    z <- KalmanRun(y, Z, -1)
    resid <- z$resid
    cn <- switch(type, level = c("level"), trend = c("level", "slope"),
                 BSM = c("level", "slope", "sea"))
    states <- z$states
    if (type == "BSM") states <- states[, 1L:3L]
    dimnames(states) <- list(NULL, cn)
    states <- ts(states, start = xtsp[1L], frequency = nf)
    coef <- pmax(coef * vx, 0)
    names(coef) <- switch(type,
                          level = c("level", "epsilon"),
                          trend = c("level", "slope", "epsilon"),
                          BSM = c("level", "slope", "seas", "epsilon"))
    loglik <- -length(y) * res$value - 0.5 * sum(!is.na(y)) * log(2 * pi)
    loglik0 <- -length(y) * res$value + length(y) * log(2 * pi)
    structure(list(coef = coef, loglik = loglik, loglik0 = loglik0, data = y,
                   residuals = resid, fitted = states, model = Z,
                   model0 = Z, xtsp = xtsp,
                   convergence = res$convergence),
              class = "StructTS")
}


tsSmooth <- function(object, ...) UseMethod("tsSmooth")

tsSmooth.StructTS <- function(object, ...) {
    res <- KalmanSmooth(object$data, object$model0, -1L)$smooth
    fit <- object$fitted
    res <- res[, seq_len(ncol(fit)), drop = FALSE]
    dimnames(res) <- dimnames(fit)
    ts(res, start = object$xtsp[1L], frequency = object$xtsp[3L])
}


