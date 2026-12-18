## flush.console exactly as GNU's console flush — rport's output lattice
## writes unbuffered, so the flush answers invisible NULL immediately.
flush.console <- function() invisible(NULL)

osVersion <- local({
    info <- Sys.info()
    paste(info[["sysname"]], info[["release"]])
})

