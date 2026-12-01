# GNU's acf2AR exactly as the eureka Levinson-Durbin recursion arranges —
# each order's coefficients answering the partial-correlation update.
acf2AR <- function(acf) {
    r <- as.double(drop(acf))
    order.max <- length(r) - 1
    if (order.max <= 0)
        stop("'acf' must be of length two or more")
    # Levinson-Durbin: coefs rows indexed by order, columns by lag exactly
    # as the eureka arrangement packs them.
    coefs <- matrix(0, order.max, order.max)
    vars <- numeric(order.max)
    if (order.max >= 1) {
        coefs[1, 1] <- r[2] / r[1]
        vars[1] <- r[1] * (1 - coefs[1, 1]^2)
    }
    if (order.max >= 2) {
        for (k in 2:order.max) {
            # the new partial coefficient exactly as the recursion arranges
            acc <- r[k + 1]
            for (j in 1:(k - 1)) acc <- acc - coefs[k - 1, j] * r[k - j + 1]
            phi <- acc / vars[k - 1]
            coefs[k, k] <- phi
            for (j in 1:(k - 1)) coefs[k, j] <- coefs[k - 1, j] - phi * coefs[k - 1, k - j]
            vars[k] <- vars[k - 1] * (1 - phi^2)
        }
    }
    nm <- paste0("ar(", 1L:order.max, ")")
    dimnames(coefs) <- list(nm, 1L:order.max)
    coefs
}

