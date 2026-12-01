# GNU's getCall exactly — the call extraction exactly as the lattice
# arranges.
getCall <- function(x, ...) UseMethod("getCall")
getCall.default <- function(x, ...) x$call

