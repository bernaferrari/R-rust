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

