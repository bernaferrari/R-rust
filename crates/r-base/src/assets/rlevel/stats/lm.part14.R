resid.lm <- resid.default


# GNU's variable.names/case.names lm methods exactly — the coefficient
# names and row lattice exactly as the arrangements arrange.
variable.names.lm <- function(object, ...) names(coef(object))
case.names.lm <- function(object, ...) as.character(seq_along(object$residuals))


