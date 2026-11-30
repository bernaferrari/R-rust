# GNU's is.symbol exactly — the name-type predicate aliased exactly as
# base arranges.
is.symbol <- function(x) typeof(x) == "symbol"
is.name <- is.symbol


