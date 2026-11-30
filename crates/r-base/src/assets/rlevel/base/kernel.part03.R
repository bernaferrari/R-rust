# GNU's kernel arrangement exactly — the symmetric coefficient lattice
# exactly as the daniell arrangement arranges.
kernel <- function(coef, m = 2, r = coef, name = "unknown", ...) {
    # GNU's arrangement exactly — the coefficients store the center plus
    # one side exactly as the symmetric half lattice arranges, the class
    # tskernel exactly as the print/df/bandwidth methods dispatch.
    if (is.character(coef) && coef %in% c("daniell", "daniel")) {
        coef <- rep(1 / (2 * m + 1), m + 1)
    }
    structure(list(coef = coef, m = m, r = r, name = name), class = "tskernel")
}
df.kernel <- function(k) {
    i <- (-k$m):k$m
    2 / sum(k$coef[abs(i) + 1L]^2)
}

bandwidth.kernel <- function(k) {
    i <- (-k$m):k$m
    sqrt(sum((1/12 + i^2) * k$coef[abs(i) + 1L]))
}

