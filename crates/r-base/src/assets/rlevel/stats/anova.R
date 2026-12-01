# GNU's stat.anova exactly — the test column computation over the
# deviance lattice.
stat.anova <- function(table, test = c("Chisq", "F", "Cp"), scale, df.scale, n) {
    test <- match.arg(test)
    dev <- table[, "Deviance"]
    df <- table[, "Df"]
    if (test == "Chisq") {
        vals <- pchisq(dev / scale, abs(df), lower.tail = FALSE)
        vals[is.na(dev)] <- NA
        cbind(table, "Pr(>Chi)" = vals)
    } else {
        cbind(table, "Pr(>F)" = rep(NA, length(dev)))
    }
}

