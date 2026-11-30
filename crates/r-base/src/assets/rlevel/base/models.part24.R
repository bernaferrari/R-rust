# GNU's extraction generics exactly — the deviance, residual degrees of
# freedom and observation count arrangements.
deviance <- function(object, ...) UseMethod("deviance")
deviance.default <- function(object, ...) object$deviance
df.residual <- function(object, ...) UseMethod("df.residual")
df.residual.default <- function(object, ...) object$df.residual
