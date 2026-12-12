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
        valideta = stats$valideta, dispersion = NA_real_),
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
        dev.resids = function(y, mu, wt) .binomial_dev_resids(y, mu, wt),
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

