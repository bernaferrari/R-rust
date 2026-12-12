for (n in c(100L,1000L,8170L)) {
    options(warning.length=n)
    for (s in c("x","本","é")) {
        input <- strrep(s,10000L)
        prefix <- 'character class "'
        limit <- (n - 1L - nchar(prefix,"bytes")) %/% nchar(s,"bytes")
        expected <- paste0(prefix,strrep(s,limit))
        observed <- character()
        value <- tryCatch(withCallingHandlers(utils::charClass(65L,input),
                        error=function(e) {
                            observed <<- conditionMessage(e)
                            invisible(gc())
                        }),
                error=function(e) {
                    invisible(gc())
                    conditionMessage(e)
                })
        stopifnot(identical(observed,expected),identical(value,expected),
                  identical(geterrmessage(),expected),validUTF8(value))
        stopifnot(identical(utils::charClass(65L,"upper"),TRUE))
    }
}
