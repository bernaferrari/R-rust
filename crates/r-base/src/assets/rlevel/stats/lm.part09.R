simulate.lm <- function(object, nsim = 1, seed = NULL, ...) {
    ftd <- fitted(object)
    n <- length(ftd)
    ntot <- n * nsim
    vars <- deviance(object) / df.residual(object)
    val <- ftd + rnorm(ntot, sd = sqrt(vars))
    out <- list()
    for (j in 1:nsim) {
        out[[paste0("sim_", j)]] <- val[((j - 1) * n + 1):(j * n)]
    }
    class(out) <- "data.frame"
    out
}


