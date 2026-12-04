# GNU's zapsmall exactly — rounding depth scales continuously with the
# maximum magnitude's log10 rather than flooring it to an integer order.
zapsmall <- function(x, digits = getOption("digits"),
                     mFUN = function(x, ina) max(abs(x[!ina])), min.d = 0L) {
    if (length(digits) == 0L) stop("invalid 'digits'")
    if (all(ina <- is.na(x))) return(x)
    mx <- mFUN(x, ina)
    if (is.infinite(mx) && any(is.infinite(digits))) x
    else round(x, digits = if (mx > 0) max(min.d, digits - as.numeric(log10(mx))) else digits)
}
