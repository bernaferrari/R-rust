# GNU's family constructors exactly — the link lattice resolving through
# substitute/deparse and make.link exactly as the arrangement arranges,
# the deviance residuals and mean derivatives computed in pure R exactly
# as the registered C arrangements compute them.

.binomial_dev_resids <- function(y, mu, wt) {
    ## GNU's C_binomial_dev_resids exactly — y_log_y answering zero at the
    ## boundary exactly as the saturated lattice arranges.
    dev <- numeric(length(y))
    lmu <- length(mu); lwt <- length(wt)
    for (i in seq_along(y)) {
        yi <- y[i]
        ## GNU's length-one recycling exactly — the scalar mu/wt lattice
        ## answering the single element at every position exactly as the
        ## C arrangement's index discipline arranges.
        mui <- if (lmu > 1) mu[i] else mu[1]
        wi <- if (lwt > 1) wt[i] else wt[1]
        if (yi > 0) dev[i] <- dev[i] + yi * log(yi/mui)
        if (yi < 1) dev[i] <- dev[i] + (1 - yi) * log((1 - yi)/(1 - mui))
        dev[i] <- 2 * wi * dev[i]
    }
    dev
}

binomial <- function(link = "logit") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("logit", "probit", "cloglog", "cauchit", "log", "identity")
    family <- "binomial"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    variance <- function(mu) mu * (1 - mu)
    validmu <- function(mu) all(is.finite(mu)) && all(mu > 0 & mu < 1)
    dev.resids <- function(y, mu, wt) .binomial_dev_resids(y, mu, wt)
    aic <- function(y, n, mu, wt, dev) {
        m <- if(any(n > 1)) n else wt
        -2*sum(ifelse(m > 0, (wt/m), 0)*
               dbinom(round(m*y), round(m), mu, log=TRUE))
    }
    initialize <- expression({
        if (NCOL(y) == 1) {
            if (is.factor(y)) y <- y != levels(y)[1L]
            n <- rep.int(1, nobs)
            y[weights == 0] <- 0
            if (any(y < 0 | y > 1))
                stop("y values must be 0 <= y <= 1")
            mustart <- (weights * y + 0.5)/(weights + 1)
            m <- weights * y
            if(any(abs(m - round(m)) > 1e-3))
                warning(gettextf("non-integer #successes in a %s glm!", "binomial"),
                        domain = NA)
        }
        else if (NCOL(y) == 2) {
            if(any(abs(y - round(y)) > 1e-3))
                warning(gettextf("non-integer counts in a %s glm!", "binomial"),
                        domain = NA)
            n <- (y1 <- y[, 1L]) + y[, 2L]
            y <- y1/n; if(any(n0 <- n == 0)) y[n0] <- 0
            weights <- weights * n
            mustart <- (n * y + 0.5)/(n + 1)
        }
        else stop(gettextf(
          "for the '%s' family, y must be a vector of 0 and 1's\nor a 2 column matrix where col 1 is no. successes and col 2 is no. failures",
                           "binomial"),
                 domain = NA)
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = 1),
        class = "family")
}

poisson <- function(link = "log") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("log", "identity", "sqrt")
    family <- "poisson"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    variance <- function(mu) mu
    validmu <- function(mu) all(is.finite(mu)) && all(mu > 0)
    dev.resids <- function(y, mu, wt) {
        r <- mu * wt
        p <- which(y > 0)
        r[p] <- (wt * (y * log(y/mu) - (y - mu)))[p]
        2 * r
    }
    aic <- function(y, n, mu, wt, dev) -2*sum(dpois(y, mu, log=TRUE)*wt)
    initialize <- expression({
        if (any(y < 0))
            stop("negative values not allowed for the 'Poisson' family")
        n <- rep.int(1, nobs)
        mustart <- y + 0.1
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = 1),
        class = "family")
}

Gamma <- function(link = "inverse") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("inverse", "log", "identity")
    family <- "Gamma"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    variance <- function(mu) mu^2
    validmu <- function(mu) all(is.finite(mu)) && all(mu > 0)
    dev.resids <- function(y, mu, wt)
        -2 * wt * (log(ifelse(y == 0, 1, y/mu)) - (y - mu)/mu)
    aic <- function(y, n, mu, wt, dev) {
        nobs <- length(y)
        nobs * (log(dev/nobs * 2 * pi) + 1) + 2 - sum(log(wt))
    }
    initialize <- expression({
        n <- rep.int(1, nobs)
        if (is.null(etastart) && is.null(start) && is.null(mustart) &&
            ((family$link == "inverse" && any(y == 0)) ||
             (family$link == "log" && any(y <= 0))))
            stop("cannot find valid starting values: please specify some")
        mustart <- y
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}

inverse.gaussian <- function(link = "1/mu^2") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("1/mu^2", "inverse", "identity", "log")
    family <- "inverse.gaussian"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    variance <- function(mu) mu^3
    validmu <- function(mu) all(is.finite(mu)) && all(mu > 0)
    dev.resids <- function(y, mu, wt) wt * (y - mu)^2 / (y * mu^2)
    aic <- function(y, n, mu, wt, dev) {
        nobs <- length(y)
        nobs * (log(dev/nobs * 2 * pi) + 1) + 2 - sum(log(wt))
    }
    initialize <- expression({
        n <- rep.int(1, nobs)
        mustart <- y
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}

quasi <- function(link = "identity", variance = "constant") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("inverse", "log", "identity", "1/mu^2", "sqrt", "logit",
        "probit", "cloglog", "cauchit")
    family <- "quasi"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    vtemp <- substitute(variance)
    if (!is.character(vtemp))
        vtemp <- deparse(vtemp)
    variance <- switch(vtemp,
        constant = function(mu) rep.int(1, length(mu)),
        `mu(1-mu)` = function(mu) mu * (1 - mu),
        mu = function(mu) mu,
        `mu^2` = function(mu) mu^2,
        `mu^3` = function(mu) mu^3,
        stop(gettextf("%s variance function not recognised", sQuote(vtemp)),
            domain = NA))
    validmu <- function(mu) TRUE
    dev.resids <- function(y, mu, wt) wt * ((y - mu)^2)
    aic <- function(y, n, mu, wt, dev) NA
    initialize <- expression({
        n <- rep.int(1, nobs)
        mustart <- y
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}
