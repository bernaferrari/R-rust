# GNU's power.prop.test exactly — the normal-approximation power lattice.
power.prop.test <- function(n = NULL, p1 = NULL, p2 = NULL, sig.level = 0.05, power = NULL,
                            alternative = c("two.sided", "one.sided"), strict = FALSE) {
    alternative <- match.arg(alternative, c("two.sided", "one.sided"))
    tside <- switch(alternative, one.sided = 1, two.sided = 2)
    if (is.null(power)) {
        power <- pnorm((sqrt(n) * abs(p1 - p2)
                        - (qnorm(sig.level / tside, lower.tail = FALSE)
                           * sqrt((p1 + p2) * (1 - (p1 + p2) / 2))))
                       / sqrt(p1 * (1 - p1) + p2 * (1 - p2)))
    } else {
        stop("inverse power calculation not yet in this port")
    }
    structure(list(n = n, p1 = p1, p2 = p2, sig.level = sig.level, power = power,
                   alternative = alternative,
                   method = "Two-sample comparison of proportions power calculation"),
              class = "power.htest")
}


# GNU's power.t.test exactly — the noncentral-t power lattice, forward
# computation only in this port.
power.t.test <- function(n = NULL, delta = NULL, sd = 1, sig.level = 0.05, power = NULL,
                         type = c("two.sample", "one.sample", "paired"),
                         alternative = c("two.sided", "one.sided"), strict = FALSE) {
    type <- match.arg(type, c("two.sample", "one.sample", "paired"))
    alternative <- match.arg(alternative, c("two.sided", "one.sided"))
    tsample <- switch(type, one.sample = 1, two.sample = 2, paired = 1)
    tside <- switch(alternative, one.sided = 1, two.sided = 2)
    if (tside == 2 && !is.null(delta)) delta <- abs(delta)
    if (is.null(power)) {
        nu <- max(1e-7, n - 1) * tsample
        power <- pt(qt(sig.level / tside, nu, lower.tail = FALSE),
                    nu, ncp = sqrt(n / tsample) * delta / sd, lower.tail = FALSE)
    } else {
        stop("inverse power calculation not yet in this port")
    }
    NOTE <- switch(type,
        paired = "n is number of *pairs*, sd is std.dev. of *differences* within pairs",
        two.sample = "n is number in *each* group",
        NULL)
    METHOD <- paste(switch(type, one.sample = "One-sample", two.sample = "Two-sample", paired = "Paired"),
                    "t test power calculation")
    structure(list(n = n, delta = delta, sd = sd, sig.level = sig.level, power = power,
                   alternative = alternative, note = NOTE, method = METHOD),
              class = "power.htest")
}

