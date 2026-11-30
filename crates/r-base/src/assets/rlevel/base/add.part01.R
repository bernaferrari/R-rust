# GNU's factor.scope exactly as the scope lattice arranges.
factor.scope <- function(factor, scope) {
    drop <- scope$drop
    add <- scope$add
    if (length(factor) && !is.null(drop)) {
        nmdrop <- colnames(drop)
        facs <- factor
        if (length(drop)) {
            nmfac <- colnames(factor)
            nmfac0 <- vapply(strsplit(nmfac, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            nmdrop0 <- vapply(strsplit(nmdrop, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            where <- match(nmdrop0, nmfac0, 0L)
            facs <- factor[, -where, drop = FALSE]
            nmdrop <- nmfac[-where]
        }
        else nmdrop <- colnames(factor)
        if (ncol(facs) > 1) {
            keep <- rep.int(TRUE, ncol(facs))
            f <- crossprod(facs > 0)
            for (i in seq(keep)) keep[i] <- max(f[i, -i]) != f[i, i]
            nmdrop <- nmdrop[keep]
        }
    }
    else nmdrop <- character()
    if (!length(add))
        nmadd <- character()
    else {
        nmfac <- colnames(factor)
        nmadd <- colnames(add)
        if (!is.null(nmfac)) {
            nmfac0 <- vapply(strsplit(nmfac, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            nmadd0 <- vapply(strsplit(nmadd, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            where <- match(nmfac0, nmadd0, 0L)
            nmadd <- nmadd[-where]
            add <- add[, -where, drop = FALSE]
        }
        if (ncol(add) > 1) {
            keep <- rep.int(TRUE, ncol(add))
            f <- crossprod(add > 0)
            for (i in seq(keep)) keep[-i] <- keep[-i] & (f[i, -i] < f[i, i])
            nmadd <- nmadd[keep]
        }
    }
    list(drop = nmdrop, add = nmadd)
}

# GNU's add.scope/drop.scope exactly as the factor.scope orchestration arranges.
add.scope <- function(terms1, terms2) {
    terms1 <- terms(terms1)
    terms2 <- terms(terms2)
    factor.scope(attr(terms1, "factors"), list(add = attr(terms2, "factors")))$add
}
drop.scope <- function(terms1, terms2) {
    terms1 <- terms(terms1)
    f2 <- if (missing(terms2))
        numeric()
    else attr(terms(terms2), "factors")
    factor.scope(attr(terms1, "factors"), list(drop = f2))$drop
}

