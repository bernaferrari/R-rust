# GNU's strftime exactly as base/R/datetime.R arranges — a thin generic
# forwarding wrapper over the POSIXlt conversion and format method. The
# directive scanner itself lives in datetime.R before this fragment.
strftime <- function(x, format = "", tz = "", usetz = FALSE, ...)
    format(as.POSIXlt(x, tz = tz), format = format, usetz = usetz, ...)
