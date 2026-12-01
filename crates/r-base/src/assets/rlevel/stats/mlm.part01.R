## GNU's estVar exactly — the SSD object's variance estimate dividing
## the sum-of-squares decomposition by its degrees of freedom.
estVar <- function(x) UseMethod("estVar")
estVar.SSD <- function(x) x$SSD / x$df

