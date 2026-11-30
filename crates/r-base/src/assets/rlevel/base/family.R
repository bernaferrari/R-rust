## GNU's GLM family lattice exactly — make.link switching on the link
## name exactly as the switch arrangement arranges, the logit class
## implemented in pure R exactly as the C arrangements compute.
make.link <- function(link) {
    switch(link,
        logit = {
            linkfun <- function(mu) log(mu/(1 - mu))
            linkinv <- function(eta) {
                ## GNU's logistic arrangement exactly — the expit lattice
                ## stable across the sign exactly as the C arranges.
                pos <- eta >= 0
                ans <- numeric(length(eta))
                ans[pos] <- 1/(1 + exp(-eta[pos]))
                ans[!pos] <- exp(eta[!pos])/(1 + exp(eta[!pos]))
                ans
            }
            mu.eta <- function(eta) {
                pos <- eta >= 0
                ans <- numeric(length(eta))
                ans[pos] <- { e <- exp(-eta[pos]); e/(1 + e)^2 }
                ans[!pos] <- { e <- exp(eta[!pos]); e/(1 + e)^2 }
                pmax(ans, .Machine$double.eps)
            }
            valideta <- function(eta) TRUE
        },
        probit = {
            linkfun <- function(mu) qnorm(mu)
            linkinv <- function(eta) {
                thresh <- -qnorm(.Machine$double.eps)
                eta <- pmin(pmax(eta, -thresh), thresh)
                pnorm(eta)
            }
            mu.eta <- function(eta) pmax(dnorm(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        cauchit = {
            linkfun <- function(mu) qcauchy(mu)
            linkinv <- function(eta) {
                thresh <- -qcauchy(.Machine$double.eps)
                eta <- pmin(pmax(eta, -thresh), thresh)
                pcauchy(eta)
            }
            mu.eta <- function(eta) pmax(dcauchy(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        cloglog = {
            linkfun <- function(mu) log(-log(1 - mu))
            linkinv <- function(eta) pmax(pmin(-expm1(-exp(eta)),
                1 - .Machine$double.eps), .Machine$double.eps)
            mu.eta <- function(eta) {
                eta <- pmin(eta, 700)
                pmax(exp(eta) * exp(-exp(eta)), .Machine$double.eps)
            }
            valideta <- function(eta) TRUE
        },
        identity = {
            linkfun <- function(mu) mu
            linkinv <- function(eta) eta
            mu.eta <- function(eta) rep.int(1, length(eta))
            valideta <- function(eta) TRUE
        },
        log = {
            linkfun <- function(mu) log(mu)
            linkinv <- function(eta) pmax(exp(eta), .Machine$double.eps)
            mu.eta <- function(eta) pmax(exp(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        sqrt = {
            linkfun <- function(mu) sqrt(mu)
            linkinv <- function(eta) eta^2
            mu.eta <- function(eta) 2 * eta
            valideta <- function(eta) all(is.finite(eta)) && all(eta > 0)
        },
        `1/mu^2` = {
            linkfun <- function(mu) 1/mu^2
            linkinv <- function(eta) 1/sqrt(eta)
            mu.eta <- function(eta) -1/(2 * eta^1.5)
            valideta <- function(eta) all(is.finite(eta)) && all(eta > 0)
        },
        inverse = {
            linkfun <- function(mu) 1/mu
            linkinv <- function(eta) 1/eta
            mu.eta <- function(eta) -1/(eta^2)
            valideta <- function(eta) all(is.finite(eta)) && all(eta != 0)
        },
        stop(gettextf("%s link not recognised", sQuote(link)), domain = NA))
    structure(list(linkfun = linkfun, linkinv = linkinv, mu.eta = mu.eta,
        valideta = valideta, name = link), class = "link-glm")
}

## GNU's family-resolution lattice exactly — the constructors switching
## the link through substitute/deparse exactly as the family arrangement
## arranges.
.family_link_stats <- function(link, okLinks, family) {
    linktemp <- substitute(link)
    NULL
}
gaussian <- function(link = "identity") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("inverse", "log", "identity")
    family <- "gaussian"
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
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = function(mu) rep.int(1, length(mu)),
        dev.resids = function(y, mu, wt) wt * ((y - mu)^2),
        aic = function(y, n, mu, wt, dev) {
            nobs <- length(y)
            nobs * (log(dev/nobs * 2 * pi) + 1) + 2 - sum(log(wt))
        },
        mu.eta = stats$mu.eta,
        initialize = expression({
            n <- rep.int(1, nobs)
            if (is.null(etastart) && is.null(start) && is.null(mustart) &&
                ((family$link == "inverse" && any(y == 0)) ||
                 (family$link == "log" && any(y <= 0))))
                stop("cannot find valid starting values: please specify some")
            mustart <- y
        }),
        validmu = function(mu) TRUE,
        valideta = stats$valideta),
        class = "family")
}
quasibinomial <- function(link = "logit") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("logit", "probit", "cloglog", "cauchit", "log", "identity")
    family <- "quasibinomial"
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
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = function(mu) mu * (1 - mu),
        dev.resids = function(y, mu, wt) {
            ## GNU's binomial deviance exactly — the saturated lattice
            ## answering zero at exact fit exactly as the arrangement arranges.
            dev <- numeric(length(y))
            for (i in seq_along(y)) {
                yi <- y[i]; mui <- mu[i]; wi <- wt[i]
                if (yi > 0) dev[i] <- dev[i] + yi * log(yi/mui)
                if (yi < 1) dev[i] <- dev[i] + (1 - yi) * log((1 - yi)/(1 - mui))
                dev[i] <- 2 * wi * dev[i]
            }
            dev
        },
        aic = function(y, n, mu, wt, dev) NA,
        mu.eta = stats$mu.eta,
        initialize = expression({
            if (any(y < 0 | y > 1))
                stop("y values must be 0 <= y <= 1")
            mustart <- (weights * y + 0.5)/(weights + 1)
            n <- rep.int(1, nobs)
        }),
        validmu = function(mu) all(is.finite(mu)) && all(0 < mu & mu < 1),
        valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}
quasipoisson <- function(link = "log") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("log", "identity", "sqrt")
    family <- "quasipoisson"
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
    aic <- function(y, n, mu, wt, dev) NA
    initialize <- expression({
        if (any(y < 0)) stop("negative values not allowed for the 'quasiPoisson' family")
        n <- rep.int(1, nobs)
        mustart <- y + 0.1
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}

## GNU's family extraction exactly — the generic dispatching to the
## default component pull exactly as the arrangement arranges.
family <- function(object, ...) UseMethod("family")
family.default <- function(object, ...) object$family

