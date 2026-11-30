zapsmall <- function(x, digits = getOption("digits")) {
    ## GNU's significant-digit arrangement exactly: rounding depth scales
    ## with the magnitude order — non-finite and missing values excluded
    ## from the maximum yet riding through the rounding untouched.
    ina <- is.na(x) | !is.finite(x)
    if (all(ina)) {
        return(x)
    }
    mx <- max(abs(x[!ina]))
    round(x, digits = if (mx > 0) max(0, digits - floor(log10(mx))) else 0)
}

