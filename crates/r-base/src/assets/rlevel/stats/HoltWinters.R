# GNU's HoltWinters exactly — the recursion ported from HoltWinters.c with
# the start-value lattice through decompose and the L-BFGS-B corner clamping.
HoltWinters <- function(x, alpha = NULL, beta = NULL, gamma = NULL,
                        seasonal = c("additive", "multiplicative"),
                        start.periods = 2, l.start = NULL, b.start = NULL, s.start = NULL,
                        optim.start = c(alpha = 0.3, beta = 0.1, gamma = 0.1),
                        optim.control = list()) {
    x <- as.ts(x)
    seasonal <- match.arg(seasonal, c("additive", "multiplicative"))
    f <- frequency(x)
    if (is.null(gamma) || gamma > 0) {
        if (start.periods < 2) stop("need at least 2 periods to compute seasonal start values")
    }
    start.time <- f + 1
    wind <- start.periods * f
    st <- decompose(ts(x[1:wind], start = start(x), frequency = f), seasonal)
    if (is.null(l.start) || is.null(b.start)) {
        dat <- na.omit(st$trend)
        cf <- .lm.fit(x = cbind(1, seq_along(dat)), y = dat)$coefficients
        if (is.null(l.start)) l.start <- cf[1]
        if (is.null(b.start)) b.start <- cf[2]
    }
    if (is.null(s.start)) s.start <- st$figure
    lenx <- length(x)
    len <- lenx - start.time + 1
    hw <- function(alpha, beta, gamma) {
        alpha <- max(min(alpha, 1), 0)
        beta <- max(min(beta, 1), 0)
        gamma <- max(min(gamma, 1), 0)
        a <- l.start
        b <- b.start
        sse <- 0
        level <- numeric(len + 1)
        trend <- numeric(len + 1)
        season <- numeric(len + f)
        level[1] <- a
        trend[1] <- b
        season[1:f] <- s.start
        is.mult <- seasonal == "multiplicative"
        for (i in start.time:lenx) {
            i0 <- i - start.time + 2
            s0 <- i0 + f - 1
            xhat <- level[i0 - 1] + trend[i0 - 1]
            stmp <- season[s0 - f]
            if (is.mult) xhat <- xhat * stmp else xhat <- xhat + stmp
            res <- x[i] - xhat
            sse <- sse + res * res
            if (is.mult) {
                level[i0] <- alpha * (x[i] / stmp) + (1 - alpha) * (level[i0 - 1] + trend[i0 - 1])
            } else {
                level[i0] <- alpha * (x[i] - stmp) + (1 - alpha) * (level[i0 - 1] + trend[i0 - 1])
            }
            trend[i0] <- beta * (level[i0] - level[i0 - 1]) + (1 - beta) * trend[i0 - 1]
            if (is.mult) {
                season[s0] <- gamma * (x[i] / level[i0]) + (1 - gamma) * stmp
            } else {
                season[s0] <- gamma * (x[i] - level[i0]) + (1 - gamma) * stmp
            }
        }
        list(SSE = sse, level = level, trend = trend, season = season)
    }
    if (is.null(alpha) && is.null(beta) && is.null(gamma)) {
        error <- function(p) hw(p[1], p[2], p[3])$SSE
        sol <- optim(c(0.3, 0.1, 0.1), error, method = "L-BFGS-B",
                     lower = c(0, 0, 0), upper = c(1, 1, 1))
        alpha <- sol$par[1]
        beta <- sol$par[2]
        gamma <- sol$par[3]
    } else if (is.null(alpha) && is.null(beta)) {
        error <- function(p) hw(p[1], p[2], gamma)$SSE
        sol <- optim(c(0.3, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        alpha <- sol$par[1]
        beta <- sol$par[2]
    } else if (is.null(alpha) && is.null(gamma)) {
        error <- function(p) hw(p[1], beta, p[2])$SSE
        sol <- optim(c(0.3, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        alpha <- sol$par[1]
        gamma <- sol$par[2]
    } else if (is.null(beta) && is.null(gamma)) {
        error <- function(p) hw(alpha, p[1], p[2])$SSE
        sol <- optim(c(0.1, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        beta <- sol$par[1]
        gamma <- sol$par[2]
    } else if (is.null(alpha)) {
        error <- function(p) hw(p, beta, gamma)$SSE
        alpha <- optimize(error, lower = 0, upper = 1)$minimum
    } else if (is.null(beta)) {
        error <- function(p) hw(alpha, p, gamma)$SSE
        beta <- optimize(error, lower = 0, upper = 1)$minimum
    } else if (is.null(gamma)) {
        error <- function(p) hw(alpha, beta, p)$SSE
        gamma <- optimize(error, lower = 0, upper = 1)$minimum
    }
    final <- hw(alpha, beta, gamma)
    # the fitted lattice exactly as GNU: xhat columns with the series offset
    fitted.values <- matrix(0, len, 4)
    idx <- start.time:lenx
    for (k in seq_along(idx)) {
        i0 <- idx[k] - start.time + 2
        s0 <- i0 + f - 1
        xhat <- final$level[i0 - 1] + final$trend[i0 - 1]
        stmp <- final$season[s0 - f]
        if (seasonal == "multiplicative") xhat <- xhat * stmp else xhat <- xhat + stmp
        fitted.values[k, 1] <- xhat
        fitted.values[k, 2] <- final$level[i0 - 1]
        fitted.values[k, 3] <- final$trend[i0 - 1]
        fitted.values[k, 4] <- stmp
    }
    colnames(fitted.values) <- c("xhat", "level", "trend", "season")
    coefficients <- c(
        final$level[len + 1],
        final$trend[len + 1],
        final$season[(len + 1):(len + f)]
    )
    names(coefficients) <- c("a", "b", paste0("s", 1:f))
    structure(list(fitted = fitted.values, x = x,
                   alpha = alpha, beta = beta, gamma = gamma,
                   coefficients = coefficients,
                   seasonal = seasonal, SSE = final$SSE),
              class = "HoltWinters")
}


