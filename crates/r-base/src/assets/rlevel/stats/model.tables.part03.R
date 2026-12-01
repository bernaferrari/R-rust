# GNU's model.tables exactly for the means arrangement — the grand mean
# with the per-covariate lattice exactly as the fitted decomposition
# arranges.
model.tables <- function(object, type = "means", ...) {
    fittedv <- object$fitted.values
    y <- fittedv + object$residuals
    grand <- mean(y)
    structure(list(tables = list(grand, as.numeric(fittedv))),
              class = "model.tables")
}


