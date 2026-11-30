# GNU's power.anova.test exactly — the noncentral-F power lattice.
power.anova.test <- function(groups = NULL, n = NULL, between.var = NULL, within.var = NULL,
                             sig.level = 0.05, power = NULL) {
    if (is.null(power)) {
        lambda <- (groups - 1) * n * (between.var / within.var)
        power <- pf(qf(sig.level, groups - 1, (n - 1) * groups, lower.tail = FALSE),
                    groups - 1, (n - 1) * groups, lambda, lower.tail = FALSE)
    } else {
        stop("inverse power calculation not yet in this port")
    }
    structure(list(groups = groups, n = n, between.var = between.var,
                   within.var = within.var, sig.level = sig.level, power = power,
                   note = "n is number in each group",
                   method = "Balanced one-way analysis of variance power calculation"),
              class = "power.htest")
}


