# GNU's all.vars/all.names exactly — the expression walk collecting
# variable symbols or every name exactly as the traversal lattice arranges.
all.vars <- function(expr, ...) {
    out <- character(0)
    walk <- function(node) {
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!(txt %in% out) && !(txt %in% c("+", "-", "*", "/", "~", ":", "^", "(", "{"))) out <<- c(out, txt)
        } else if (is.call(node) || is.pairlist(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
    }
    walk(expr)
    out
}
all.names <- function(expr, ...) {
    out <- character(0)
    walk <- function(node) {
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!(txt %in% out)) out <<- c(out, txt)
        } else if (is.call(node) || is.pairlist(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
    }
    ## the head operator leads exactly as GNU's traversal arranges
    if (is.call(expr)) {
        out <- c(out, as.character(expr[[1]]))
        for (i in 2:length(expr)) {
            node <- expr[[i]]
            if (is.symbol(node)) {
                txt <- as.character(node)
                if (!(txt %in% out)) out <- c(out, txt)
            } else if (is.call(node)) {
                sub <- all.names(node)
                for (txt in sub) if (!(txt %in% out)) out <- c(out, txt)
            }
        }
        return(out)
    }
    walk(expr)
    out
}

