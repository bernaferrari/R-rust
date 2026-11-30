reorder.factor <- function(x, X, FUN = mean, ...) {
    scores <- tapply(X, x, FUN)
    lev <- levels(x)
    sc <- as.numeric(scores[lev])
    o <- order(sc)
    newlev <- lev[o]
    f <- factor(as.character(x), levels = newlev)
    ## GNU's scores arrangement exactly — the tapply lattice rides in the
    ## original level order exactly as the attribute arrangement arranges.
    attr(f, "scores") <- sc
    names(attr(f, "scores")) <- lev
    f
}


