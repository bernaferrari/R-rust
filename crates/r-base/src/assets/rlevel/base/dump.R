## GNU's dump() public lattice, implemented through the same dput writer
## that .Internal(dump) uses: each named object is introduced by an
## assignment header and then deparsed onto the connection in order.
dump <- function(list, file = "dumpdata.R", append = FALSE,
                 control = "all", envir = parent.frame(),
                 evaluate = TRUE)
{
    ex <- vapply(list, exists, NA, envir = envir)
    if(!any(ex)) return(invisible(character()))
    if(is.character(file)) {
        if(nzchar(file)) {
            file <- file(file, if(append) "a" else "w")
            on.exit(close(file), add = TRUE)
        } else file <- stdout()
    }
    written <- character()
    for(xname in list[ex]) {
        cat(paste0(xname, " <-\n"), file = file)
        value <- get(xname, envir = envir)
        if(!evaluate) value <- substitute(value)
        dput(value, file = file, control = control)
        written <- c(written, xname)
    }
    invisible(written)
}
