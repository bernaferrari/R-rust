# GNU's try exactly as base defines it — the error handler captures the
# condition message into the try-error classed string, silent suppressing
# the report.
try <- function(expr, silent = FALSE,
                outFile = getOption("try.outFile", default = stderr())) {
    tryCatch(expr, error = function(e) {
        message <- conditionMessage(e)
        byteMessage <- !validUTF8(message)
        call <- conditionCall(e)
        if (!is.null(call)) {
            ## GNU's patch exactly: a doTryCatch attribution reads the
            ## user-visible try invocation instead — the implementation
            ## frames of tryCatch collapse into the primitive here, so the
            ## frame walk answers the try call at the shallowest negative
            ## index reaching past the handler itself.
            if (identical(call[[1L]], quote(doTryCatch)))
                call <- sys.call(-1L)
            dcall <- deparse(call)[1L]
            prefix <- paste("Error in", dcall, ": ")
            sm <- strsplit(message, "\n", useBytes = byteMessage)[[1L]]
            w <- 14L + nchar(dcall, type = "w") +
                nchar(sm[1L], type = if (byteMessage) "bytes" else "w")
            if (is.na(w))
                w <- 14L + nchar(dcall, type = "b") + nchar(sm[1L], type = "b")
            if (!is.na(w) && w > 75L)
                prefix <- paste0(prefix, "\n  ")
        } else prefix <- "Error : "
        msg <- if (byteMessage)
            rawToChar(c(charToRaw(prefix), charToRaw(message), as.raw(10L)))
        else paste0(prefix, message, "\n")
        ## GNU's legacy error-message slot and public reporting lattice —
        ## silent suppresses the report, while options(show.error.messages)
        ## suppresses only the visible cat exactly as base arranges.
        .Internal(seterrmessage(msg[1L]))
        if (!silent && isTRUE(getOption("show.error.messages"))) {
            cat(msg, file = outFile)
            .Internal(printDeferredWarnings())
        }
        invisible(structure(msg, class = "try-error", condition = e))
    })
}

RNGversion <- function(vstr)
{
    vnum <- as.numeric(strsplit(as.character(vstr), ".", fixed=TRUE)[[1L]])
    if (length(vnum) < 2L)
	stop("malformed version string")
    if (vnum[1L] == 0 && vnum[2L] < 99) # R < 1.0.0
	invisible(RNGkind("Wichmann-Hill", "Buggy Kinderman-Ramage", "Rounding", "Buggy BTPE"))
    else if (vnum[1L] == 0 || vnum[1L] == 1 && vnum[2L] <= 6) # R <= 1.6.z
	invisible(RNGkind("Marsaglia-Multicarry", "Buggy Kinderman-Ramage", "Rounding", "Buggy BTPE"))
    else if (vnum[1L] <= 2 || vnum[1L] == 3 && vnum[2L] <= 5) # R <= 3.5.z
	invisible(RNGkind("Mersenne-Twister", "Inversion", "Rounding", "Buggy BTPE"))
    else if (vnum[1L] <= 3 || vnum[1L] == 4 && vnum[2L] <= 6) # R <= 4.6.z
	invisible(RNGkind("Mersenne-Twister", "Inversion", "Rejection", "Buggy BTPE"))
    else # R > 4.6.z
	invisible(RNGkind("Mersenne-Twister", "Inversion", "Rejection", "BTPE"))
}
