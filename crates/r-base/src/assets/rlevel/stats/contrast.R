## GNU's contrast lattice exactly — .Diag answering the dimnamed identity
## exactly as the contrast arrangements consume.
.Diag <- function(levels, sparse = FALSE) {
    n <- length(levels)
    d <- diag(n)
    rownames(d) <- levels
    colnames(d) <- levels
    d
}

## GNU's contr.treatment verbatim exactly as stats arranges.
contr.treatment <- function(n, base = 1, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        if (base < 1 || base > n)
            stop("baseline group number out of range")
        contr <- contr[, -base, drop = FALSE]
    }
    contr
}

## GNU's contr.sum exactly — the sum-to-zero arrangement.
contr.sum <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        contr <- contr[, -n, drop = FALSE]
        contr[n, ] <- -1
        colnames(contr) <- NULL
    }
    contr
}

## GNU's contr.helmert exactly — the orthogonal arrangement.
contr.helmert <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- matrix(0, nrow = n, ncol = n - 1)
    for (j in seq_len(n - 1)) {
        contr[1:j, j] <- -1
        contr[j + 1, j] <- j
    }
    if (!contrasts)
        contr <- .Diag(levels, sparse = sparse)
    else {
        rownames(contr) <- levels
        colnames(contr) <- NULL
    }
    contr
}

## GNU's contrasts extraction exactly — the option lattice reading the
## unordered/ordered arrangement exactly as stats arranges.
contrasts <- function(x, contrasts = TRUE, sparse = FALSE) {
    if (is.logical(x))
        x <- factor(x, levels = c(FALSE, TRUE))
    if (!is.factor(x))
        stop("contrasts apply only to factors")
    if (!contrasts)
        return(.Diag(levels(x), sparse = sparse))
    ctr <- attr(x, "contrasts")
    if ((NL <- is.null(ctr)) || is.character(ctr)) {
        if (NL) {
            oc <- getOption("contrasts")
            ctr <- if (!is.null(oc)) oc[[if (is.ordered(x)) 2 else 1]]
                else "contr.treatment"
        }
        ctrfn <- get(ctr, mode = "function", envir = parent.frame())
        ctr <- ctrfn(levels(x), contrasts = contrasts)
    }
    ctr
}
