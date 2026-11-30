## is.pairlist exactly as GNU's type probe arrangement.
is.pairlist <- function(x) is.null(x) || typeof(x) == "pairlist"

