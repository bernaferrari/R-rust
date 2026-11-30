# GNU's simulate.lm exactly — the fitted mean with the normal noise
# lattice in the exact RNG stream order.
simulate <- function(object, nsim = 1, seed = NULL, ...) UseMethod("simulate")
