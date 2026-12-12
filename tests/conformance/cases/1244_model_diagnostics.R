# Regression coverage for the model and data import paths used together.
line <- function(...) { cat(...); cat("\n") }
dat <- read.table(text = "x y\n1 1\n2 2\n3 4\n   \n4 5\n5 6\n6 7", header = TRUE)
for (keep in c(FALSE, TRUE)) {
    fit <- lm(y ~ x, data = dat, x = keep, y = TRUE)
    line(fit$y, identical(resid(fit), residuals(fit)))
    line(model.matrix(fit)[, 2])
    line(round(hatvalues(fit), 7))
    line(round(cooks.distance(fit), 7))
}
line(class(formula(aov(y ~ x, dat))))
line(tryCatch(dat[, c(1, NA)], error = conditionMessage))

# Explicit initial centres avoid differences caused by random sampling.
for (method in c("Hartigan-Wong", "Lloyd", "MacQueen")) {
    z <- kmeans(matrix(c(1, 2, 4, 10, 11, 13), ncol = 1),
                centers = matrix(c(1, 10), ncol = 1), algorithm = method)
    line(method, z$cluster, z$centers, z$withinss)
    line(fitted(z, "classes"), fitted(z, "centers"))
}
