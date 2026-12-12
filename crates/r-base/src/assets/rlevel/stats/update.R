update.formula <- function(old, new, ...) {
    old <- as.formula(old)
    new <- as.formula(new)
    oldenv <- attr(old, ".Environment")
    newenv <- attr(new, ".Environment")
    oldlhs <- if (length(old) == 3L) old[[2L]] else NULL
    oldrhs <- if (length(old) == 3L) old[[3L]] else old[[2L]]
    haslhs <- length(new) == 3L
    newlhs <- if (haslhs) new[[2L]] else NULL
    newrhs <- if (haslhs) new[[3L]] else new[[2L]]
    # Walk the call tree without building an R call stack for each term.
    # Replace each dot once, leaving the inserted expression untouched.
    subst_dot <- function(node, replacement) {
        dot <- as.name(".")
        parent <- NULL
        i <- 1L
        repeat {
            if (is.call(node) && i <= length(node)) {
                parent <- list(node, i, parent)
                node <- node[[i]]
                i <- 1L
            } else {
                if (identical(node, dot)) node <- replacement
                if (is.null(parent)) return(node)
                value <- node
                node <- parent[[1L]]
                i <- parent[[2L]]
                parent <- parent[[3L]]
                node[i] <- list(value)
                i <- i + 1L
            }
        }
    }
    rhs <- subst_dot(newrhs, oldrhs)
    lhs <- if (haslhs) subst_dot(newlhs, oldlhs) else oldlhs
    out <- if (is.null(lhs)) {
        f <- ~x
        f[[2L]] <- rhs
        f
    } else {
        f <- x ~ y
        f[[2L]] <- lhs
        f[[3L]] <- rhs
        f
    }
    attr(out, ".Environment") <- if (!is.null(oldenv)) oldenv else newenv
    class(out) <- "formula"
    formula(terms(out, simplify = TRUE))
}
