# GNU's update.formula exactly — the dot-expansion merge exactly as the
# arrangement arranges.
update.formula <- function(old, new, ...) {
    ## GNU's structural merge exactly as C_updateform arranges — the dot
    ## in the new rhs expanding to the old rhs parse tree, the dot in the
    ## new lhs to the old lhs, never a textual substitution.
    old <- as.formula(old)
    new <- as.formula(new)
    oldenv <- attr(old, ".Environment")
    newenv <- attr(new, ".Environment")
    oldlhs <- if (length(old) == 3L) old[[2L]] else NULL
    oldrhs <- if (length(old) == 3L) old[[3L]] else old[[2L]]
    haslhs <- length(new) == 3L
    newlhs <- if (haslhs) new[[2L]] else NULL
    newrhs <- if (haslhs) new[[3L]] else new[[2L]]
    subst_dot <- function(node) {
        if (is.symbol(node)) {
            if (identical(node, as.name("."))) oldrhs else node
        } else if (is.call(node)) {
            parts <- lapply(as.list(node), function(el) {
                if (is.symbol(el) || is.call(el)) subst_dot(el) else el
            })
            for (i in seq_along(parts)) node[[i]] <- parts[[i]]
            node
        } else node
    }
    subst_dot_lhs <- function(node) {
        if (is.null(node)) return(NULL)
        if (is.symbol(node)) {
            if (identical(node, as.name("."))) oldlhs else node
        } else if (is.call(node)) {
            parts <- lapply(as.list(node), function(el) {
                if (is.symbol(el) || is.call(el)) subst_dot_lhs(el) else el
            })
            for (i in seq_along(parts)) node[[i]] <- parts[[i]]
            node
        } else node
    }
    rhs <- subst_dot(newrhs)
    lhs <- if (haslhs) subst_dot_lhs(newlhs) else oldlhs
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
    ## GNU exactly — the old formula's environment winning, the new
    ## formula's answering only when the old carries none.
    attr(out, ".Environment") <- if (!is.null(oldenv)) oldenv else newenv
    class(out) <- "formula"
    ## GNU's simplify pass exactly — the terms arrangement flattening
    ## the expanded tree exactly as formula(terms(simplify=TRUE))
    ## arranges.
    formula(terms(out, simplify = TRUE))
}
