# GNU's ordering-surrogate methods exactly — datetimes expose their epoch
# payload rather than ranking it, POSIXlt converting through its as.double
# method, and difftimes likewise exposing the elapsed numeric payload.
xtfrm.POSIXct <- function(x) as.numeric(x)
xtfrm.POSIXlt <- function(x) as.double(x)  # has POSIXlt method
xtfrm.difftime <- function(x) as.numeric(x)

is.numeric.POSIXt <- function(x) FALSE
is.numeric.difftime <- function(x) FALSE

