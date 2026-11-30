# GNU's family constructors exactly — the link lattice exactly as the
# family arrangement arranges; the object carries the family/link names
# with the link function pair exactly as the class lattice requires.
.make_family <- function(family, link, linkfun, linkinv, variance, dev.resids, aic, mu.eta) {
    structure(list(family = family, link = link, linkfun = linkfun, linkinv = linkinv,
                   variance = variance, dev.resids = dev.resids, aic = aic, mu.eta = mu.eta),
              class = "family")
}

binomial <- function(link = "logit") {
    linktemp <- link
    .make_family("binomial", linktemp,
        function(mu) if (linktemp == "probit") qnorm(mu) else log(mu / (1 - mu)),
        function(eta) if (linktemp == "probit") pnorm(eta) else 1 / (1 + exp(-eta)),
        function(mu) mu * (1 - mu),
        function(y, mu, wt) -2 * wt * (y * log(mu) + (1 - y) * log(1 - mu)),
        function(y, n, mu, wt, dev) -2 * sum(wt * (y * log(mu) + (1 - y) * log(1 - mu))),
        function(eta) rep(1, length(eta)))
}

poisson <- function(link = "log") {
    linktemp <- link
    .make_family("poisson", linktemp,
        function(mu) if (linktemp == "log") log(mu) else if (linktemp == "identity") mu else sqrt(mu),
        function(eta) if (linktemp == "log") exp(eta) else if (linktemp == "identity") eta else eta^2,
        function(mu) mu,
        function(y, mu, wt) {
            r <- mu * wt
            sel <- y > 0
            for (i in seq_along(y)) {
                if (sel[i]) r[i] <- wt[i] * (y[i] * log(y[i] / mu[i]) - (y[i] - mu[i])) else r[i] <- wt[i] * mu[i]
            }
            2 * r
        },
        function(y, n, mu, wt, dev) -2 * sum(wt * (y * log(mu) - mu)),
        function(eta) if (linktemp == "log") exp(eta) else if (linktemp == "identity") rep(1, length(eta)) else 2 * eta)
}

Gamma <- function(link = "inverse") {
    linktemp <- link
    .make_family("Gamma", linktemp,
        function(mu) mu^-1,
        function(eta) eta^-1,
        function(mu) mu^2,
        function(y, mu, wt) -2 * wt * (log(y/mu) - (y - mu)/mu),
        function(y, n, mu, wt, dev) -2 * sum(wt * log(y/mu)),
        function(eta) rep(1, length(eta)))
}

inverse.gaussian <- function(link = "1/mu^2") {
    .make_family("inverse.gaussian", link,
        function(mu) mu^-2,
        function(eta) eta^(-1/2),
        function(mu) mu^3,
        function(y, mu, wt) wt * (y - mu)^2 / (y * mu^2),
        function(y, n, mu, wt, dev) 0,
        function(eta) rep(1, length(eta)))
}

quasi <- function(link = "identity", variance = "constant") {
    linktemp <- link
    .make_family("quasi", linktemp,
        function(mu) if (linktemp == "logit") log(mu/(1-mu)) else if (linktemp == "log") log(mu) else mu,
        function(eta) if (linktemp == "logit") 1/(1+exp(-eta)) else if (linktemp == "log") exp(eta) else eta,
        function(mu) rep(1, length(mu)),
        function(y, mu, wt) rep(0, length(y)),
        function(y, n, mu, wt, dev) 0,
        function(eta) rep(1, length(eta)))
}

