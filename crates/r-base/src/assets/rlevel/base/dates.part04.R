trunc.Date <- function(x, units = c("days", "months", "years"), ...) {
    units <- match.arg(units)
    if (units == "days") return(x)
    lt <- as.POSIXlt(x)
    if (units == "months") {
        lt$mday <- 1
    } else {
        lt$mday <- 1
        lt$mon <- 0
    }
    as.Date(paste(lt$year + 1900, lt$mon + 1, lt$mday, sep = "-"))
}
is.numeric.Date <- function(x) FALSE
xtfrm.Date <- function(x) as.numeric(x)
