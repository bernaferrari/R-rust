# GNU's as.character.Date exactly as the ISO formatting arranges.
as.character.Date <- function(x, ...) {
    days <- unclass(x)
    lt <- as.POSIXlt(days * 86400, tz = "GMT")
    paste(sprintf("%04d", lt$year + 1900), sprintf("%02d", lt$mon + 1), sprintf("%02d", lt$mday), sep = "-")
}
## GNU's format.Date exactly — the format argument riding strftime
## exactly as the arrangement arranges, missing format answering the
## ISO rendering exactly as as.character.Date arranges.
format.Date <- function(x, format, ...) {
    if (missing(format)) as.character.Date(x) else strftime(x, format)
}


