# GNU's as.character.Date exactly as the ISO formatting arranges.
as.character.Date <- function(x, ...) {
    days <- unclass(x)
    lt <- as.POSIXlt(days * 86400, tz = "GMT")
    result <- paste(sprintf("%04d", lt$year + 1900), sprintf("%02d", lt$mon + 1), sprintf("%02d", lt$mday), sep = "-")
    result[is.na(days)] <- NA_character_
    result[is.nan(days)] <- "NaN"
    result[is.infinite(days)] <- ifelse(days[is.infinite(days)] > 0, "Inf", "-Inf")
    names(result) <- names(x)
    result
}
## GNU's format.Date exactly — the format argument riding strftime
## exactly as the arrangement arranges, missing format answering the
## ISO rendering exactly as as.character.Date arranges.
format.Date <- function(x, format, ...) {
    if (missing(format)) as.character.Date(x) else strftime(x, format)
}



print.Date <- function(x, max = NULL, ...)
{
    if(is.null(max)) max <- getOption("max.print", 9999L)
    if(max < length(x)) {
        print(format(x[seq_len(max)]), max=max+1, ...)
        cat(" [ reached 'max' / getOption(\"max.print\") -- omitted",
            length(x) - max, 'entries ]\n')
    } else if(length(x))
        print(format(x), max = max, ...)
    else
        cat(class(x)[1L], "of length 0\n")
    invisible(x)
}
