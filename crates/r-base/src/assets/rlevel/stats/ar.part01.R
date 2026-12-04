# GNU's ar.yw lattice — the multivariate path solves the Whittle
# recursion over the autocovariance array, while the univariate path keeps
# the Levinson-Durbin arrangement from acf.part02.R.
ar <- function(x, aic = TRUE, order.max = NULL, demean = TRUE, ...) {
    series <- deparse1(substitute(x))
    xfreq <- frequency(as.ts(x))
    if (!is.null(dim(x)) && ncol(as.matrix(x)) > 1L) {
        x <- as.matrix(as.ts(x))
        nser <- ncol(x)
        if (demean) {
            xm <- colMeans(x, na.rm = TRUE)
            x <- sweep(x, 2L, xm, check.margin = FALSE)
        } else xm <- rep.int(0, nser)
        n.used <- nrow(x)
        n.obs <- sum(!is.na(x[, 1L]))
        if (is.null(order.max)) order.max <- min(n.obs - 1L, floor(10 * log10(n.obs)))
        order.max <- floor(order.max)
        xacf <- acf(x, type = "covariance", lag.max = order.max, plot = FALSE,
            demean = FALSE, na.action = na.pass)$acf
        A <- B <- array(0, dim = c(order.max + 1L, nser, nser))
        A[1L, , ] <- B[1L, , ] <- diag(nser)
        EA <- EB <- xacf[1L, , , drop = TRUE]
        partialacf <- array(dim = c(order.max, nser, nser))
        xaic <- numeric(order.max + 1L)
        solve.yw <- function(m) {
            betaA <- betaB <- 0
            for (i in 0L:m) {
                betaA <- betaA + A[i + 1L, , ] %*% xacf[m + 2L - i, , ]
                betaB <- betaB + B[i + 1L, , ] %*% t(xacf[m + 2L - i, , ])
            }
            KA <- -t(qr.solve(t(EB), t(betaA)))
            KB <- -t(qr.solve(t(EA), t(betaB)))
            EB <<- (diag(nser) - KB %*% KA) %*% EB
            EA <<- (diag(nser) - KA %*% KB) %*% EA
            Aold <- A
            Bold <- B
            for (i in seq_len(m + 1L)) {
                A[i + 1L, , ] <<- Aold[i + 1L, , ] + KA %*% Bold[m + 2L - i, , ]
                B[i + 1L, , ] <<- Bold[i + 1L, , ] + KB %*% Aold[m + 2L - i, , ]
            }
        }
        cal.aic <- function(m) {
            logdet <- determinant.matrix(EA)$modulus
            n.obs * logdet + 2 * m * nser * nser
        }
        cal.resid <- function() {
            resid <- array(0, dim = c(n.used - order, nser))
            for (i in 0L:order)
                resid <- resid + tcrossprod(x[(order - i + 1L):(n.used - i), , drop = FALSE], ar[i + 1L, , ])
            rbind(matrix(NA, order, nser), resid)
        }
        order <- 0L
        for (m in 0L:order.max) {
            xaic[m + 1L] <- cal.aic(m)
            if (!aic || xaic[m + 1L] == min(xaic[seq_len(m + 1L)])) {
                ar <- A
                order <- m
                var.pred <- EA * n.obs / (n.obs - nser * (m + 1L))
            }
            if (m < order.max) {
                solve.yw(m)
                partialacf[m + 1L, , ] <- -A[m + 2L, , ]
            }
        }
        xaic <- setNames(xaic - min(xaic), 0L:order.max)
        resid <- cal.resid()
        snames <- colnames(x)
        if (order) {
            ar <- -ar[2L:(order + 1L), , , drop = FALSE]
            dimnames(ar) <- list(seq_len(order), snames, snames)
        } else {
            ar <- array(0, dim = c(0L, nser, nser), dimnames = list(NULL, snames, snames))
        }
        dimnames(var.pred) <- list(snames, snames)
        dimnames(partialacf) <- list(seq_len(order.max), snames, snames)
        colnames(resid) <- colnames(x)
        return(structure(list(order = order, ar = ar, var.pred = var.pred,
            x.mean = drop(xm), aic = xaic, n.used = n.used, n.obs = n.obs,
            order.max = order.max, partialacf = partialacf, resid = resid,
            method = "Yule-Walker", series = series, frequency = xfreq), class = "ar"))
    }
    x <- as.numeric(x)
    if (demean) {
        xm <- mean(x)
        x <- x - xm
    } else xm <- 0
    n.used <- length(x)
    n.obs <- length(x)
    if (is.null(order.max)) order.max <- min(n.obs - 1, floor(10 * log10(n.obs)))
    order.max <- floor(order.max)
    r <- .acf_covariance(x, order.max)
    z <- .eureka(order.max, r)
    coefs <- z$coefs
    vars <- z$vars
    var.pred <- c(r[1], vars)
    xaic <- n.obs * log(var.pred) + 2 * (0:order.max) + 2 * demean
    maic <- min(xaic)
    xaic <- xaic - maic
    order <- if (aic) (0:order.max)[xaic == 0] else order.max
    arcoef <- if (order > 0) coefs[order, 1:order] else numeric()
    var.pred <- var.pred[order + 1]
    var.pred <- var.pred * n.obs / (n.obs - (order + 1))
    structure(list(order = order, ar = arcoef, var.pred = var.pred, x.mean = xm,
         aic = xaic, n.used = n.used, n.obs = n.obs, order.max = order.max,
         frequency = xfreq, method = "Yule-Walker", series = series), class = "ar")
}
