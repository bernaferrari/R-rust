# GNU's all.vars/all.names exactly — the expression walk collecting
# variable symbols or every name exactly as the traversal lattice arranges.
# A call's function position is a function name rather than a variable when
# functions=FALSE; operands walk recursively either way. Expression vectors
# traverse elementwise, while ordinary lists and pairlists are not expression
# objects in GNU's internal lattice.
all.vars <- function(expr, functions = FALSE, max.names = -1L, unique = TRUE) {
    out <- character(0)
    walk <- function(node) {
        if (max.names >= 0L && length(out) >= max.names) return(invisible(NULL))
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!unique || !(txt %in% out)) out <<- c(out, txt)
        } else if (is.call(node)) {
            if (functions && length(node) >= 1L) walk(node[[1L]])
            if (length(node) >= 2L) {
                for (i in 2L:length(node)) walk(node[[i]])
            }
        } else if (is.expression(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
        invisible(NULL)
    }
    walk(expr)
    if (max.names >= 0L && length(out) > max.names) out <- out[seq_len(max.names)]
    out
}
all.names <- function(expr, functions = TRUE, max.names = -1L, unique = FALSE) {
    out <- character(0)
    walk <- function(node) {
        if (max.names >= 0L && length(out) >= max.names) return(invisible(NULL))
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!unique || !(txt %in% out)) out <<- c(out, txt)
        } else if (is.call(node)) {
            if (functions && length(node) >= 1L) walk(node[[1L]])
            if (length(node) >= 2L) {
                for (i in 2L:length(node)) walk(node[[i]])
            }
        } else if (is.expression(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
        invisible(NULL)
    }
    walk(expr)
    if (max.names >= 0L && length(out) > max.names) out <- out[seq_len(max.names)]
    out
}
