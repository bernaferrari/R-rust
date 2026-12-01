# GNU's na.action exactly — the extraction lattice exactly as the
# arrangement arranges.
na.action <- function(object, ...) UseMethod("na.action")
na.action.default <- function(object, ...) object$na.action

