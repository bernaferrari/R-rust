## GNU's match.fun exactly — the function resolution exactly as the
## arrangement arranges.
match.fun <- function(FUN, descend = TRUE) {
    if (is.function(FUN)) return(FUN)
    if (is.character(FUN)) {
        fn <- get(FUN, mode = "function", envir = parent.frame())
        return(fn)
    }
    stop("argument not interpretable as function")
}


# GNU's char.expand verbatim — the eval(nomatch) forcing arrangement
# surfacing promise evaluation exactly as the oracle attributes it.
char.expand <- function(input, target, nomatch = stop("no match"))
{
    if(length(input) != 1L)
	stop("'input' must have length 1")
    if(!(is.character(input) && is.character(target)))
	stop("'input' and 'target' must be character vectors")
    y <- .Internal(charmatch(input, target, NA_integer_))
    if(anyNA(y)) eval(nomatch)
    target[y]
}

# GNU's file.choose wrapper verbatim — the internal answering the
# headless cancellation surface exactly as platform.c arranges.
file.choose <- function(new=FALSE) .Internal(file.choose(new))
