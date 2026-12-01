# GNU's power exactly — the eta-transform lattice exactly as the
# arrangement arranges.
power <- function(lambda = 1) {
    if (lambda == 1) {
        list(name = "identity", linkfun = function(mu) mu, linkinv = function(eta) eta)
    } else if (lambda == 2) {
        list(name = "mu^2", linkfun = function(mu) mu^2, linkinv = function(eta) sqrt(eta))
    } else if (lambda == 0) {
        list(name = "log(mu)", linkfun = function(mu) log(mu), linkinv = function(eta) exp(eta))
    } else if (lambda == -1) {
        list(name = "1/mu", linkfun = function(mu) 1 / mu, linkinv = function(eta) 1 / eta)
    } else {
        list(name = paste0("mu^", lambda), linkfun = function(mu) mu^lambda, linkinv = function(eta) eta^(1 / lambda))
    }
}

