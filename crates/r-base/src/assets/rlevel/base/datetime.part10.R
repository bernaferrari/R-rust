# GNU's ordering-surrogate methods exactly — datetimes expose their epoch
# payload rather than ranking it, POSIXlt converting through its as.double
# method, and difftimes likewise exposing the elapsed numeric payload.
xtfrm.POSIXct <- function(x) as.numeric(x)
xtfrm.POSIXlt <- function(x) as.double(x)  # has POSIXlt method
xtfrm.difftime <- function(x) as.numeric(x)

# GNU's as.double.difftime exactly — explicit units rescale through the
# units<-.difftime lattice before the elapsed payload unclasses to double.
as.double.difftime <- function(x, units = "auto", ...)
{
    if (units != "auto") units(x) <- units
    as.vector(x, "double")
}

is.numeric.POSIXt <- function(x) FALSE
is.numeric.difftime <- function(x) FALSE

