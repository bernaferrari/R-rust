# GNU's as.character.Date and format.Date exactly as base/R/dates.R arranges.
as.character.Date <- function(x, ...) as.character(as.POSIXlt(x), ...)

format.Date <- function(x, format = "%Y-%m-%d", ...)
{
    ## Use the native ISO conversion for ordinary whole days. Keep names,
    ## exceptional values and custom formatting on the POSIXlt path.
    if (identical(format, "%Y-%m-%d") && ...length() == 0L &&
        identical(class(x), "Date") && is.null(names(x)) && is.null(dim(x))) {
        days <- unclass(x)
        ## Epoch day bounds for years 1000 through 9999.
        if (all(is.finite(days)) && all(days == floor(days)) &&
            all(days >= -354285 & days <= 2932896))
            return(as.character(x))
    }
    format(as.POSIXlt(x), format = format, ...)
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
