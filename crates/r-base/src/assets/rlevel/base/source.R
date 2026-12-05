## GNU's echo lattice exactly — the autoprint arrangement: each
## expression deparses behind the prompt, continuation lines behind the
## continue prompt, evaluation interleaving the visible prints exactly
## as source(echo = TRUE) arranges.
.echo_exprs <- function(exprs, local) {
    prompt <- getOption("prompt")
    if (is.null(prompt)) prompt <- "> "
    continue <- getOption("continue")
    if (is.null(continue)) continue <- "+ "
    width.cutoff <- max(20, getOption("width"))
    control <- c("keepInteger", "showAttributes", "keepNA")
    val <- NULL
    for (expr in exprs) {
        ## source(exprs=) deparses a length-one expression vector, then
        ## strips the outer expression() wrapper. That outer frame affects
        ## GNU's width-break indentation, so it is semantically significant
        ## rather than a cosmetic detour.
        ei <- eval(call("expression", expr))
        dep <- paste(deparse(ei, width.cutoff = width.cutoff, control = control), collapse = "\n")
        dep <- substr(dep, 12L, 1e6L)
        dep <- substr(dep, 1L, nchar(dep, type = "chars") - 1L)
        lines <- strsplit(dep, "\n", fixed = TRUE)[[1L]]
        cat(prompt, lines[1], "\n", sep = "")
        if (length(lines) > 1)
            for (l in lines[-1]) cat(continue, l, "\n", sep = "")
        v <- withVisible(eval(expr, envir = local))
        val <- v$value
        if (v$visible) print(v$value)
    }
    invisible(val)
}

## GNU's withAutoprint exactly — braced expressions unwrap to their
## statements exactly as the source arrangement arranges.
withAutoprint <- function(exprs, evaluated = FALSE, local = parent.frame(),
                          print. = TRUE, echo. = TRUE, ...) {
    if (!evaluated) {
        exprs <- substitute(exprs)
        if (is.call(exprs) && identical(exprs[[1]], as.name("{"))) {
            flat <- as.list(exprs)[-1]
        } else {
            flat <- list(exprs)
        }
    } else {
        flat <- if (is.list(exprs)) exprs else list(exprs)
    }
    .echo_exprs(flat, local)
}

